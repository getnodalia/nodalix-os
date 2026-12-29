"""Exercise production lifecycle code with unavailable external D-Bus services."""
import ast
import logging
import tempfile
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock

ROOT = Path(__file__).resolve().parents[1] / 'phone-link/src/iphonebridge'

class BusError(Exception):
    def __init__(self, name='org.freedesktop.DBus.Error.ServiceUnknown'):
        self.name = name
    def get_dbus_name(self): return self.name
    def get_dbus_message(self): return 'Maximum advertisements reached'

def load(filename, names, **scope):
    tree = ast.parse((ROOT / filename).read_text())
    nodes = [ast.ImportFrom(module='__future__', names=[ast.alias(name='annotations')], level=0)]
    nodes += [n for n in tree.body if isinstance(n, (ast.ClassDef, ast.FunctionDef)) and n.name in names]
    env = dict(log=logging.getLogger('resilience'), dbus=SimpleNamespace(exceptions=SimpleNamespace(DBusException=BusError), String=lambda value: value), **scope)
    exec(compile(ast.fix_missing_locations(ast.Module(body=nodes, type_ignores=[])), filename, 'exec'), env)
    return SimpleNamespace(**env)

class PhoneResilience(unittest.TestCase):
    def hfp(self):
        bus = Mock()
        dbus = SimpleNamespace(
            exceptions=SimpleNamespace(DBusException=BusError),
            Interface=lambda obj, _: obj,
            Boolean=lambda value: value,
        )
        # Interface is injected after loading to keep the helper defaults simple.
        mod = load(
            'hfp/ofono_client.py',
            ['HfpManager', '_safe_remove'],
            system_bus=bus,
            OFONO='org.ofono',
            _MGR_IFACE='org.ofono.Manager',
            _MODEM_IFACE='org.ofono.Modem',
            _VCM_IFACE='org.ofono.VoiceCallManager',
        )
        mod.HfpManager.start.__globals__['dbus'] = dbus
        return mod.HfpManager(Mock()), bus

    def test_missing_ofono_proxy_and_getmodems_are_nonfatal(self):
        for stage in ('proxy', 'query'):
            with self.subTest(stage=stage):
                manager, bus = self.hfp()
                if stage == 'proxy': bus.get_object.side_effect = BusError()
                else: bus.get_object.return_value.GetModems.side_effect = BusError()
                self.assertFalse(manager.start())
                self.assertEqual(manager._mgr_matches, [])
                self.assertIsNone(manager._modem_path)

    def test_partial_subscription_is_cleaned_and_retry_recovers(self):
        manager, bus = self.hfp()
        proxy = bus.get_object.return_value
        proxy.GetModems.return_value = []
        subscription = Mock()
        proxy.connect_to_signal.side_effect = [subscription, BusError()]
        self.assertFalse(manager.start())
        subscription.remove.assert_called_once()
        proxy.connect_to_signal.side_effect = None
        self.assertTrue(manager.start())
        count = proxy.connect_to_signal.call_count
        self.assertTrue(manager.start())
        self.assertEqual(proxy.connect_to_signal.call_count, count)
        manager.stop()

    def test_hfp_power_request_is_async(self):
        source = (ROOT / 'hfp/ofono_client.py').read_text()
        self.assertIn('reply_handler=on_reply', source)
        self.assertIn('error_handler=on_error', source)
        self.assertIn('timeout=30', source)
        self.assertIn('_power_request_in_flight', source)

    def test_hfp_recovery_cancels_backoff_and_retries_immediately(self):
        manager, bus = self.hfp()
        manager._modem_path = '/hfp/test'
        manager._power_retry_id = 42
        manager._power_retry_attempt = 5

        proxy = bus.get_object.return_value
        proxy.GetProperties.return_value = {
            'Powered': False,
            'Interfaces': [],
        }

        glib = Mock()
        manager.recover_now.__globals__['GLib'] = glib

        self.assertFalse(manager.recover_now())

        glib.source_remove.assert_called_once_with(42)
        self.assertIsNone(manager._power_retry_id)
        self.assertEqual(manager._power_retry_attempt, 0)
        proxy.SetProperty.assert_called_once()
        args, kwargs = proxy.SetProperty.call_args
        self.assertEqual(args[:2], ('Powered', True))
        self.assertEqual(kwargs['timeout'], 30)
        self.assertTrue(manager._power_request_in_flight)

    def test_daemon_can_kick_hfp_recovery_immediately(self):
        hfp = Mock()
        hfp.ready = False
        mod = load(
            'daemon.py',
            ['Daemon'],
            SessionManager=Mock(return_value=Mock()),
            ContactsResolver=Mock(return_value=Mock()),
            config=SimpleNamespace(CALLS_ENABLED=True),
            RECONNECT_TICK_SEC=15,
        )
        daemon = mod.Daemon()
        daemon.hfp = hfp

        daemon._recover_hfp_now()

        hfp.recover_now.assert_called_once_with()

    def test_advertising_capacity_timeout_and_proxy_failure(self):
        for name in ('org.bluez.Error.NotPermitted', 'org.bluez.Error.Failed', 'org.freedesktop.DBus.Error.NoReply', 'org.freedesktop.DBus.Error.ServiceUnknown'):
            for stage in ('proxy', 'register'):
                with self.subTest(name=name, stage=stage):
                    bluez = Mock()
                    if stage == 'proxy': bluez.side_effect = BusError(name)
                    else: bluez.return_value.RegisterAdvertisement.side_effect = BusError(name)
                    mod = load('bluez_setup.py', ['register_advert'], _advert_instance=object(), _advert_owner_watch=object(), _advert_state={'registered':False,'pending':False,'generation':0}, _AncsAdvert=SimpleNamespace(PATH='/advert'), bluez=bluez, config=SimpleNamespace(ADAPTER='hci0'))
                    mod.register_advert.__globals__['dbus'].Dictionary = lambda *a, **k: {}
                    self.assertFalse(mod.register_advert())

    def test_start_keeps_ancs_map_pbap_and_service_alive(self):
        glib = Mock(); glib.timeout_add_seconds.side_effect = range(1, 20)
        ancs, hfp, sessions, listener = Mock(), Mock(), Mock(), Mock()
        hfp.start.side_effect = BusError()
        contacts = Mock(); contacts.count.return_value = 1
        bluez = Mock()
        bluez.return_value.Get.return_value = 'le'
        system_bus = Mock()
        mod = load('daemon.py', ['Daemon'], SessionManager=Mock(return_value=sessions), ContactsResolver=Mock(return_value=contacts),
                   config=SimpleNamespace(ensure_dirs=Mock(), ADAPTER='hci0', IPHONE_MAC='00:11', NOTIFICATIONS_ENABLED=True, CALLS_ENABLED=True, AUTO_RECONNECT=False, COPY_VERIFICATION_CODES=False),
                   bluez=bluez, system_bus=system_bus,
                   bluez_setup=SimpleNamespace(prepare=Mock(side_effect=BusError())), GLib=glib, SESSION_RETRY_SEC=60, RECONNECT_TICK_SEC=15, CONTACTS_REFRESH_SEC=86400,
                   AncsClient=Mock(return_value=ancs), HfpManager=Mock(return_value=hfp), JsonlSink=Mock(), LibnotifySink=Mock(),
                   MapEventListener=Mock(return_value=listener), claim_bus_name=Mock(), MessagesService=Mock(), signal=SimpleNamespace(SIGINT=2, SIGTERM=15, signal=Mock()), SessionError=RuntimeError)
        daemon = mod.Daemon()
        daemon.start()
        bluez.return_value.Set.assert_called_once_with(
            'org.bluez.Device1',
            'PreferredBearer',
            'last-seen',
        )
        ancs.start.assert_called_once()
        sessions.open_all.assert_called_once()
        listener.start.assert_called_once()
        self.assertTrue(daemon._post_sessions_done)
        self.assertIsNotNone(daemon._dbus_service)
        self.assertIsNotNone(daemon._hfp_retry_id)
        self.assertIsNotNone(daemon._bluetooth_retry_id)
        hfp.start.side_effect = None; hfp.start.return_value = True
        self.assertFalse(daemon._retry_hfp())
        self.assertIsNone(daemon._hfp_retry_id)
        mod.bluez_setup.prepare.side_effect = None; mod.bluez_setup.prepare.return_value = True
        self.assertFalse(daemon._retry_bluetooth())
        self.assertIsNone(daemon._bluetooth_retry_id)

        # Once normalized, do not keep rewriting PreferredBearer.
        bluez.return_value.Set.reset_mock()
        bluez.return_value.Get.return_value = 'last-seen'
        daemon._ensure_preferred_bearer()
        bluez.return_value.Set.assert_not_called()

    def test_advertisement_registration_does_not_block_bluez_getall_callback(self):
        state={'registered':False,'pending':False,'generation':0}
        bluez=Mock();bus=Mock()
        mod=load('bluez_setup.py',['register_advert','_reset_advert_registration'],
                 _advert_instance=object(),_advert_owner_watch=None,_advert_state=state,
                 _AncsAdvert=SimpleNamespace(PATH='/advert'),bluez=bluez,system_bus=bus,
                 config=SimpleNamespace(ADAPTER='hci0'))
        mod.register_advert.__globals__['dbus'].Dictionary=lambda *a,**k:{}
        self.assertFalse(mod.register_advert())
        self.assertTrue(state['pending'])
        self.assertFalse(mod.register_advert())
        registration=bluez.return_value.RegisterAdvertisement
        self.assertEqual(registration.call_count,1)
        registration.call_args.kwargs['reply_handler']()
        self.assertTrue(mod.register_advert())
        bus.add_signal_receiver.call_args.args[0]('org.bluez',':1.2',':1.3')
        self.assertFalse(state['registered'])
        self.assertFalse(mod.register_advert())
        self.assertEqual(registration.call_count,2)

    def test_false_bearer_property_keeps_live_inbound_ancs_subscription(self):
        mod=load('daemon.py',['Daemon'],SessionManager=Mock(),ContactsResolver=Mock(),RECONNECT_TICK_SEC=15)
        daemon=mod.Daemon();daemon.ancs=Mock();daemon.ancs.active=True
        daemon._on_le_properties_changed('org.bluez.Bearer.LE1',{'Connected':False},[])
        daemon.ancs.stop.assert_not_called()
        self.assertFalse(daemon._ancs_recover_pending)

class NotificationIcons(unittest.TestCase):
    """The notification icon is a file, so the theme that owns it matters."""

    def icon(self, themes, name):
        mod = load('sinks/libnotify.py', ['_icon'], Path=Path, _SYSTEM_THEMES=themes,
                   _SYSTEM_ICONS={'phone-symbolic': 'devices/phone-symbolic.svg',
                                  'call-start-symbolic': 'actions/call-start-symbolic.svg'})
        return mod._icon(name)

    def test_nodalix_wins_and_adwaita_covers_what_it_lacks(self):
        with tempfile.TemporaryDirectory() as root:
            nodalix, adwaita = Path(root, 'nodalix'), Path(root, 'adwaita')
            for file in (nodalix / 'actions/call-start-symbolic.svg', adwaita / 'actions/call-start-symbolic.svg',
                         adwaita / 'devices/phone-symbolic.svg'):
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text('<svg/>')
            themes = (nodalix, adwaita)
            self.assertEqual(self.icon(themes, 'call-start-symbolic'), str(nodalix / 'actions/call-start-symbolic.svg'))
            self.assertEqual(self.icon(themes, 'phone-symbolic'), str(adwaita / 'devices/phone-symbolic.svg'))
            self.assertEqual(self.icon((), 'phone-symbolic'), 'phone-symbolic')

    def test_the_nodalix_theme_is_looked_up_first(self):
        source = (ROOT / 'sinks/libnotify.py').read_text()
        self.assertLess(source.index('icons/Nodalix-Icons/symbolic'), source.index('icons/Adwaita/symbolic'))


if __name__ == '__main__': unittest.main()
