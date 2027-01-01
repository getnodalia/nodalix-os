# SPDX-License-Identifier: GPL-3.0-or-later
"""Exercise the panel broker without a running desktop or a public session bus."""
from importlib.machinery import SourceFileLoader
from importlib.util import module_from_spec, spec_from_loader
import os
from pathlib import Path
import socket
import time
import unittest
from unittest.mock import Mock, call, patch

from gi.repository import Gio, GLib

HELPER = Path(__file__).resolve().parents[1] / "compositor/data/nodalix-appmenu"
loader = SourceFileLoader("nodalix_appmenu", str(HELPER))
menu = module_from_spec(spec_from_loader(loader.name, loader))
loader.exec_module(menu)


class MenuTests(unittest.TestCase):
    def setUp(self):
        self.bus = Mock()
        self.output = []
        with patch.object(Gio, 'bus_own_name_on_connection', return_value=1):
            self.broker = menu.Broker(self.bus, self.output.append)
        self.broker.bus_query = Mock(return_value=None)
        self.addCleanup(self.broker.disconnect)

    def test_pipe_routes_focus_and_actions_and_drains_before_hangup(self):
        read, write = os.pipe()
        with os.fdopen(read, 'r') as source, os.fdopen(write, 'wb') as sink:
            sink.write(b'123 8\ninvalid\n8 1 -1\n8 2 0\n0 9\n99 10')
            sink.close()
            receiver = Mock()
            loop = GLib.MainLoop()
            timeout = GLib.timeout_add(2000, loop.quit)
            menu.listen(source.fileno(), receiver, loop)
            self.assertTrue(GLib.source_remove(timeout), 'broker should stop on EOF')
            self.assertEqual(receiver.mock_calls, [call.focus(123, 8), call.activate(8, 2, 0), call.focus(0, 9)])

    def test_nested_menu_preserves_visibility_disabled_parents_and_mnemonics(self):
        layout = (0, {}, [(1, {'label': '_Archivo'}, [
            (2, {'label': '_Abrir__otro'}, []),
            (3, {'label': 'Oculto', 'visible': False}, [(4, {'label': 'Invisible'}, [])]),
            (5, {'label': 'Recientes', 'enabled': False}, [(6, {'label': 'Informe'}, [])]),
            (7, {'label': 'Separador', 'type': 'separator'}, []),
            (8, {'label': 'Pendiente', 'children-display': 'submenu'}, []),
            (2 ** 80, {'label': 'Identificador inválido'}, []),
        ])])
        self.assertEqual(menu.flatten(layout), [('Archivo', 'Abrir_otro', True, 2),
                                                ('Archivo', 'Recientes › Informe', False, 6)])
        self.assertEqual(len(menu.label('a' * 10000)), 80)
        self.assertLessEqual(len(menu.flatten((0, {}, layout[2] * 100))), 32 * 2)

    def test_registration_is_owned_by_the_registering_connection(self):
        b = self.broker
        b.bus_query.return_value = 41
        register = GLib.Variant('(uo)', (3, '/menu'))
        remove = GLib.Variant('(u)', (3,))
        b.register(self.bus, ':1.23', None, None, 'RegisterWindow', register, Mock())
        for method, params in [('RegisterWindow', register), ('UnregisterWindow', remove)]:
            reply = Mock()
            b.register(self.bus, ':1.24', None, None, method, params, reply)
            reply.return_dbus_error.assert_called_once()
            self.assertEqual(b.windows, {3: (':1.23', '/menu', 41)})
        b.changed(self.bus, None, None, None, None, GLib.Variant('(sss)', (':1.23', ':1.23', '')))
        self.assertFalse(b.windows)

    def test_wrong_pid_and_ambiguous_window_selection_never_export_commands(self):
        b = self.broker
        b.bus_query.side_effect = [':1.2', 99]
        b.windows = {1: (':1.3', '/a', 41), 2: (':1.3', '/b', 41)}
        b.focus(41, 5)
        self.assertIsNone(b.owner)
        self.assertEqual(self.output, [[5, 1, []]])
        self.bus.call.assert_not_called()

    def test_out_of_order_replies_stale_commands_and_disabled_items_fail_closed(self):
        b = self.broker
        b.windows = {3: (':1.3', '/menu', 41)}
        b.focus(41, 5)
        self.wait_until(lambda: self.bus.call.called)
        request, late = self.bus.call.call_args.args[-2:]
        b.queue()
        self.wait_until(lambda: self.bus.call.call_count == 2)
        self.assertTrue(request.is_cancelled())
        current = self.bus.call.call_args.args[-1]
        self.bus.call_finish.return_value.unpack.return_value = (1, (0, {}, [
            (32, {'label': 'Abrir'}, []), (63, {'label': 'Cerrar', 'enabled': False}, []),
        ]))
        late(self.bus, Mock())
        self.assertEqual(len(self.output), 1)
        current(self.bus, Mock())
        self.assertEqual(self.output[-1], [5, 2, [('Menú', [['Abrir', True, 0], ['Cerrar', False, 1]])]])
        self.bus.call.reset_mock()
        for args in [(6, 2, 0), (5, 1, 0), (5, 2, -1), (5, 2, 1), (5, 2, 2)]:
            b.activate(*args)
        self.bus.call.assert_not_called()
        b.activate(5, 2, 0)
        self.assertEqual(self.bus.call.call_args.args[:4], (':1.3', '/menu', menu.DBUSMENU, 'Event'))
        self.assertEqual(self.bus.call.call_args.args[4].unpack()[:2], (32, 'clicked'))
        b.queue()
        b.activate(5, 2, 0)
        b.focus(0, 6)
        b.activate(5, 2, 0)
        self.bus.call.assert_called_once()
        self.wait_until(lambda: not b.pending)
        self.assertEqual(self.output[-1], [6, 3, []])

    def wait_until(self, predicate):
        context = GLib.MainContext.default()
        deadline = time.monotonic() + 3
        while not predicate() and time.monotonic() < deadline:
            if not context.iteration(False):
                time.sleep(0.002)
        self.assertTrue(predicate(), self.output[-2:])

    @staticmethod
    def peer(sock):
        stream = Gio.Socket.new_from_fd(sock.detach()).connection_factory_create_connection()
        return Gio.DBusConnection.new_sync(stream, None, Gio.DBusConnectionFlags.NONE)

    def test_dbusmenu_wire_layout_and_click(self):
        server, client = map(self.peer, socket.socketpair())
        self.addCleanup(client.close_sync, None)
        xml = f"""<node><interface name="{menu.DBUSMENU}">
        <method name="GetLayout">
          <arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="as" direction="in"/>
          <arg type="u" direction="out"/><arg type="(ia{{sv}}av)" direction="out"/>
        </method>
        <method name="Event">
          <arg type="i" direction="in"/><arg type="s" direction="in"/>
          <arg type="v" direction="in"/><arg type="u" direction="in"/>
        </method>
        </interface></node>"""
        events = []

        def handle(bus, sender, path, iface, method, args, reply):
            if method == 'GetLayout':
                child = GLib.Variant('(ia{sv}av)', (21, {'label': GLib.Variant('s', '_Open')}, []))
                reply.return_value(GLib.Variant('(u(ia{sv}av))', (1, (0, {}, [child]))))
            else:
                events.append(args.unpack()[:2])
                reply.return_value(None)

        interface = Gio.DBusNodeInfo.new_for_xml(xml).interfaces[0]
        self.addCleanup(server.unregister_object, menu.export(server, '/menu', interface, handle))
        self.bus.call.side_effect = lambda name, *args: client.call(None, *args)
        b = self.broker
        b.windows = {7: (':1.23', '/menu', 41)}
        b.focus(41, 5)
        self.wait_until(lambda: b.actions == [21])
        self.assertEqual(self.output[-1][2], [('Menú', [['Open', True, 0]])])
        b.activate(5, b.revision, 0)
        self.wait_until(lambda: bool(events))
        self.assertEqual(events, [(21, 'clicked')])

    def test_real_dbus_cold_submenus_load_and_invoke_only_enabled_parameterless_actions(self):
        # Private peers carry real GMenu and GAction traffic. Only the session
        # bus's owner lookup and routing are substituted for this test.
        server, client = map(self.peer, socket.socketpair())
        self.addCleanup(client.close_sync, None)
        root, group = Gio.Menu(), Gio.SimpleActionGroup()
        activated = []
        for name in ['open', 'save', 'zoom']:
            action = Gio.SimpleAction.new(name, menu.STRING if name == 'zoom' else None)
            action.connect('activate', lambda a, _: activated.append(a.get_name()))
            group.add_action(action)
            submenu = Gio.Menu()
            submenu.append(name, 'app.' + name)
            root.append_submenu(name.title(), submenu)
        self.addCleanup(server.unexport_menu_model, server.export_menu_model(menu.NATIVE, root))
        self.addCleanup(server.unexport_action_group, server.export_action_group(menu.NATIVE, group))
        b = self.broker
        b.bus_query.side_effect = [':1.23', 41]
        with (patch.object(Gio.DBusMenuModel, 'get', return_value=Gio.DBusMenuModel.get(client, None, menu.NATIVE)),
              patch.object(Gio.DBusActionGroup, 'get', return_value=Gio.DBusActionGroup.get(client, None, menu.NATIVE))):
            b.focus(41, 8)
        self.addCleanup(b.disconnect)
        self.wait_until(lambda: not b.pending and b.actions == ['open', 'save', None])
        rev = b.revision
        b.activate(8, rev, 2)
        b.activate(8, rev, 0)
        self.wait_until(lambda: bool(activated))
        self.assertEqual(activated, ['open'])
        group.lookup_action('open').set_enabled(False)
        self.wait_until(lambda: not b.pending and b.actions == [None, 'save', None])
        b.activate(8, rev, 1)
        b.activate(8, b.revision, 0)
        b.activate(8, b.revision, 1)
        self.wait_until(lambda: len(activated) >= 2)
        self.assertEqual(activated, ['open', 'save'])
        b.focus(0, 9)
        self.assertEqual(b.nodes, [])
