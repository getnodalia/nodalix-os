"""Regression tests for the compiled Nodalix session and its Settings service."""
import importlib.util
import json
from importlib.machinery import SourceFileLoader
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest import mock

from test_native_settings import settings


ROOT = Path(__file__).resolve().parents[1]
SHELL = ROOT / "gnome/nodalix-shell"


def load_script(name, path):
    loader = SourceFileLoader(name, str(ROOT / path))
    spec = importlib.util.spec_from_loader(name, loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


class SessionTests(unittest.TestCase):
    def test_greeter_is_compiled_and_only_accepts_gdm(self):
        prepare = load_script("session_prepare", "tools/prepare-nodalix-shell.py")
        manifest = json.loads((SHELL / "modules.json").read_text())
        uuid = manifest["greeter"]
        files = prepare.feature_files(SHELL)
        for name in ("metadata.json", "extension.js"):
            self.assertEqual(files[f"features/{uuid}/{name}"], ROOT / "gnome/settings/login-background" / name)
        with tempfile.TemporaryDirectory() as temp:
            overlay = Path(temp) / "nodalix-shell"
            overlay.mkdir()
            manifest["features"] = {}
            (overlay / "modules.json").write_text(json.dumps(manifest))
            login = Path(temp) / "settings/login-background"
            login.mkdir(parents=True)
            (login / "extension.js").touch()
            metadata = login / "metadata.json"
            metadata.write_text(json.dumps({"uuid": uuid, "session-modes": ["user", "gdm"]}))
            with self.assertRaisesRegex(ValueError, "only run in GDM"):
                prepare.feature_files(overlay)
            metadata.write_text(json.dumps({"uuid": uuid, "session-modes": ["gdm"]}))
            (login / "extension.js").unlink()
            with self.assertRaisesRegex(ValueError, "entry point"):
                prepare.feature_files(overlay)

    def test_low_power_is_opt_in(self):
        with tempfile.TemporaryDirectory() as directory:
            shutil.copy(SHELL / "os.nodalix.shell.gschema.xml", directory)
            subprocess.run(["glib-compile-schemas", "--strict", directory], check=True)
            source = settings.Gio.SettingsSchemaSource.new_from_directory(directory, None, False)
            schema = source.lookup("os.nodalix.shell.effects", False)
            self.assertIs(schema.get_key("low-power").get_default_value().unpack(), False)

    def test_switches_lock_and_cleanup(self):
        script = r"""
const assert = require('node:assert/strict');
const fs = require('fs');
const source = fs.readFileSync('modules.js', 'utf8');
const body = source.slice(source.indexOf('const {bundled')).replaceAll('export ', '');
const enabled = ['blur-my-shell@aunetx', 'rounded-window-corners@ztrahmet.github.io',
    'hanabi-extension@jeffshee.github.io', 'dash-to-dock@micxgx.gmail.com'];
const manifestData = fs.readFileSync('modules.json');
const {greeter, features} = JSON.parse(manifestData);
const disabled = [];
const settings = {get_boolean: () => false,
    get_strv: key => key === 'enabled-extensions' ? enabled : disabled};
const file = {get_child: () => file, get_parent: () => file, query_exists: () => true};
const errors = [];
const schema = {has_key: key => key !== 'startup-cursor'};
const Gio = {File: {new_for_path: () => file},
    SettingsSchemaSource: {get_default: () => ({lookup: () => schema})}};
const factory = new Function('Gio', 'GLib', 'global', 'manifest', 'bytes', 'Transition',
    'ExtensionState', 'logError', body + ';return {DesktopModules, records, featureSettings}');
const {DesktopModules, records, featureSettings} = factory(Gio, {getenv: () => null},
    {settings}, file, manifestData, {whenFirstFrame: async () => {}, settled: () => true},
    {INACTIVE: 2}, error => errors.push(error));
assert.equal(featureSettings(), null); // a previous package's incomplete schema
const m = Object.create(DesktopModules.prototype);
const sessionMode = {currentMode: 'user'};
let low = false;
const starts = [];
Object.assign(m, {sessionMode, effects: {get_boolean: () => low},
    features: {get_boolean: () => true}, extensionManager: {
        _unloadExtensionStylesheet: () => {}, emit: () => {},
    },
    enable: async uuid => {
        starts.push(uuid);
        records.set(uuid, {uuid, metadata: {}, stateObj: {disable() {}}});
    }});
(async () => {
    const expected = [...enabled, ...Object.keys(features)];
    low = true;
    await m.reconcile();
    assert.deepEqual(starts, expected.slice(3));
    low = false;
    await m.reconcile();
    assert.deepEqual([...records.keys()].sort(), expected.slice().sort());
    assert.equal(starts.length, expected.length);
    disabled.push(enabled[0]);
    low = true;
    await m.reconcile();
    low = false;
    await m.reconcile();
    assert(!records.has(enabled[0]));
    assert.deepEqual(disabled, [enabled[0]]);
    Object.assign(sessionMode, {isLocked: true, currentMode: 'unlock-dialog'});
    assert(!m.selectedModules().some(uuid => uuid in features));
    Object.assign(sessionMode, {isGreeter: true, currentMode: 'gdm', isLocked: false});
    assert.deepEqual(m.selectedModules(), []);
    enabled.push(greeter);
    assert.deepEqual(m.selectedModules(), [greeter]);
    disabled.push(greeter);
    assert.deepEqual(m.selectedModules(), []);
    const record = records.values().next().value;
    m.extensionManager._unloadExtensionStylesheet = () => { throw Error('style'); };
    m.extensionManager.emit = () => { throw Error('observer'); };
    m.disable(record);
    assert(!records.has(record.uuid));
    assert.deepEqual(errors.map(e => e.message), ['style', 'observer']);
    let migrated;
    disabled.push(Object.keys(features)[0]);
    m.features = {get_strv: () => [], get_user_value: () => null, set_boolean: () => false,
        set_strv: (_, keys) => { migrated = keys; }};
    m.migrateFeatures();
    assert.deepEqual(migrated, Object.values(features).slice(1));
})().catch(error => { console.error(error); process.exit(1); });
"""
        subprocess.run(["node", "-e", script], cwd=SHELL, check=True)

    def test_phone_link_drops_watch_and_ignores_clicks_while_locked(self):
        script = r"""
const assert = require('node:assert/strict');
const source = require('fs').readFileSync('connect.js', 'utf8')
    .replace(/^import .*$/gm, '').replaceAll('export ', '');
let update, click, watches = 0, launches = 0, toggle;
const mode = {allowSettings: true, connect(_, cb) { update = cb; return 42; },
    disconnect(id) { assert.equal(id, 42); update = null; }};
const Gio = {BusType: {}, BusNameWatcherFlags: {},
    bus_watch_name() { assert.equal(++watches, 1); return 7; },
    bus_unwatch_name(id) { assert.equal(id, 7); watches--; }};
const GioUnix = {DesktopAppInfo: {new: () => ({launch() { launches++; }})}};
const QuickSettings = {QuickToggle: class {connect(_, cb) { click = cb; }},
    SystemIndicator: class {quickSettingsItems = [];}};
const Link = new Function('Gio', 'GioUnix', 'GObject', 'QuickSettings', 'global',
    source + ';return NodalixConnect')(Gio, GioUnix, {registerClass: (_, c) => c},
    QuickSettings, {create_app_launch_context() {}});
const link = new Link({addExternalIndicator(i) { [toggle] = i.quickSettingsItems; }}, null, mode);
for (let i = 0; i < 100; i++) {
    mode.isLocked = true; update(); update(); click();
    assert.equal(toggle.visible, false);
    assert.equal(watches, 0);
    assert.equal(launches, 0);
    mode.isLocked = false; update(); update();
    assert.equal(toggle.visible, true);
    assert.equal(watches, 1);
}
click();
assert.equal(launches, 1);
link.destroy();
assert.equal(watches, 0);
assert.equal(update, null);
"""
        subprocess.run(["node", "-e", script], cwd=SHELL, check=True)

    def test_paused_wallpaper_keeps_its_choice_without_querying_renderer(self):
        prefs, effects = mock.Mock(), mock.Mock()
        prefs.get_string.return_value = "/tmp/wallpaper.webm"
        prefs.props.settings_schema.has_key.return_value = False
        effects.get_boolean.return_value = True
        with (mock.patch.object(settings, "wallpaper_preferences", return_value=prefs),
              mock.patch.object(settings, "installed_settings", return_value=effects),
              mock.patch.object(settings.Gio.Settings, "new") as shell,
              mock.patch.object(settings, "extension_info") as renderer):
            shell.return_value.get_strv.return_value = [settings.HANABI_UUID]
            state = json.loads(settings.wallpaper_snapshot())
        renderer.assert_not_called()
        self.assertTrue(state["requested"])
        self.assertFalse(state["playing"])
        self.assertEqual(state["path"], "/tmp/wallpaper.webm")

    def test_restart_waits_for_the_service(self):
        service = settings.SettingsService()
        with mock.patch.object(settings.Gio, "bus_get_sync") as bus:
            for field in ("busy", "checking", "automatic_busy"):
                service.state[field] = True
                reply = mock.Mock()
                service.method_call(None, None, None, None, "Restart", None, reply)
                reply.return_dbus_error.assert_called_once()
                service.state[field] = False
            bus.assert_not_called()
            reply = mock.Mock()
            service.method_call(None, None, None, None, "Restart", None, reply)
            bus.return_value.call_sync.assert_called_once()
            reply.return_value.assert_called_once()

    def test_both_update_paths_track_nodalix_shell(self):
        transaction = load_script("session_transaction", "updater/nodalix-update-transaction")
        result = subprocess.CompletedProcess([], 0, stdout="nodalix-gnome-shell 0.8.0-1\nother 1\n")
        service = settings.SettingsService()
        with mock.patch.object(subprocess, "run", return_value=result):
            for read in (service.critical_versions, transaction.critical_versions):
                self.assertEqual(read(), {"nodalix-gnome-shell": "0.8.0-1"})


class PerformanceTests(unittest.TestCase):
    def setUp(self):
        self.diag = load_script("session_diagnostics", "integrations/scripts/nodalix-diagnostics.py")

    def test_partial_package_query_includes_the_nodalix_shell(self):
        result = subprocess.CompletedProcess([], 1, stdout="nodalix-gnome-shell 0.8.0-1\nother 1\n")
        with (mock.patch.object(self.diag, "command", return_value=None),
              mock.patch.object(self.diag, "read", return_value=None),
              mock.patch.object(self.diag, "sensors", return_value={}),
              mock.patch.object(self.diag, "display_state", return_value={}),
              mock.patch.object(subprocess, "run", return_value=result) as query):
            report = self.diag.support_report()
        query.assert_called_once()
        self.assertIn("nodalix-gnome-shell", query.call_args.args[0])
        self.assertEqual(report["packages"], {"nodalix-gnome-shell": "0.8.0-1"})

    def test_process_memory_is_read_once_and_partial_pss_is_not_a_total(self):
        with tempfile.TemporaryDirectory() as temp:
            proc = Path(temp)
            for number in ("30", "31"):
                directory = proc / number
                directory.mkdir()
                (directory / "comm").write_text("gnome-shell\n")
                (directory / "stat").write_text(number + " (gnome-shell) S" + " 1" * 20)
                (directory / "status").write_text("VmRSS: 512 kB\nvoluntary_ctxt_switches: 50\n")
            (proc / "30/smaps_rollup").write_text("Pss: 250 kB\n")
            before = self.diag.processes(proc, include_pss=False)
            after = self.diag.processes(proc)
            self.assertIsNone(before[("30", "1")]["pss_bytes"])
            self.assertEqual(after[("30", "1")]["pss_bytes"], 250 * 1024)
            self.assertIsNone(after[("31", "1")]["pss_bytes"])
        with (mock.patch.object(self.diag, "processes", side_effect=[before, after]) as read,
              mock.patch.object(self.diag, "shell_low_power", side_effect=[False, True]),
              mock.patch.object(self.diag, "sensors", return_value={}),
              mock.patch.object(self.diag.time, "sleep"),
              mock.patch.object(self.diag.time, "monotonic", side_effect=[1.0, 3.0])):
            report = self.diag.sample(2)
        self.assertEqual(read.call_args_list, [mock.call(include_pss=False), mock.call()])
        self.assertIs(report["shell_low_power_start"], False)
        self.assertIs(report["shell_low_power_end"], True)
        group = report["process_groups"]["gnome-shell"]
        self.assertEqual(group["processes"], 2)
        self.assertFalse(group["pss_available"])
        self.assertIsNone(group["pss_bytes"])
