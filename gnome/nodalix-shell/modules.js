import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';

import {ExtensionState, ExtensionType, loadExtensionMetadata} from '../misc/extensionUtils.js';
import * as Transition from './transition.js';

const manifest = Gio.File.new_for_uri(import.meta.url).get_parent().get_child('modules.json');
const [, bytes] = manifest.load_contents(null);
const {bundled, desktopPackages, features, greeter} = JSON.parse(new TextDecoder().decode(bytes));
const bundledIds = new Set(bundled);
const packagedIds = new Set(desktopPackages);
// Nodalix's own features, compiled into the shell: module id -> its switch in FEATURE_SCHEMA.
const featureKeys = new Map(Object.entries(features));
const FEATURE_SCHEMA = 'os.nodalix.shell';
const featureRoot = manifest.get_parent().get_child('features');
export const PHONE_LINK_ID = 'nodalix-connect@getnodalia.com';
// The video wallpaper starts a renderer process and a media pipeline. Launching
// them while the login transition animates costs frames, so they wait for it.
const AFTER_TRANSITION = new Set(['hanabi-extension@jeffshee.github.io']);
const records = new Map();
const OPTIONAL_EFFECTS = new Set([
    'blur-my-shell@aunetx',
    'rounded-window-corners@ztrahmet.github.io',
    'hanabi-extension@jeffshee.github.io',
]);

function effectsSettings() {
    const schema = Gio.SettingsSchemaSource.get_default()?.lookup('os.nodalix.shell.effects', true);
    return schema?.has_key('low-power') ? new Gio.Settings({settings_schema: schema}) : null;
}

// Null keeps the previous behaviour: the extension lists decide and the installed copies are loaded. That is the
// emergency switch, and what happens if the schema is not installed.
function featureSettings() {
    if (GLib.getenv('NODALIX_SHELL_LEGACY_MODULES') === '1')
        return null;
    const schema = Gio.SettingsSchemaSource.get_default()?.lookup(FEATURE_SCHEMA, true);
    // A previous package may still be installed during an upgrade. Never ask
    // GSettings for a key absent from that package's compiled schema.
    if (!schema?.has_key('migrated') || [...featureKeys.values()].some(key => !schema.has_key(key)))
        return null;
    return new Gio.Settings({settings_schema: schema});
}

function moduleDirectory(uuid, builtIn = false) {
    if (builtIn && featureKeys.has(uuid))
        return featureRoot.get_child(uuid);

    const share = Gio.File.new_for_path(global.datadir);
    if (bundledIds.has(uuid))
        return share.get_child('nodalix-modules').get_child(uuid);

    if (!packagedIds.has(uuid))
        return null;
    // Read the packaged engine only. The old package location works during a
    // partial migration and never resolves to a user-installed extension.
    for (const directory of ['nodalix-runtime', 'extensions']) {
        const module = share.get_child(directory).get_child(uuid);
        if (module.get_child('extension.js').query_exists(null))
            return module;
    }
    return null;
}

export function managesModule(uuid) {
    return uuid === PHONE_LINK_ID || uuid === greeter || moduleDirectory(uuid) !== null;
}

// Existing Shell integrations can discover a built-in peer by UUID. Discovery,
// enablement, and updates of third-party extensions remain separate.
export function lookupModule(uuid) {
    return records.get(uuid);
}

export class DesktopModules {
    constructor(sessionMode, extensionManager) {
        this.sessionMode = sessionMode;
        this.extensionManager = extensionManager;
        this.settingsSignals = ['enabled-extensions', 'disabled-extensions', 'disable-user-extensions']
            .map(key => global.settings.connect(`changed::${key}`, () => this.schedule()));
        this.sessionSignal = sessionMode.connect('updated', () => this.schedule());
        this.colorSignal = St.Settings.get().connect('notify::color-scheme', () => this.reloadStyles());
        this.idleWaiters = [];
        this.nativeGreeter = sessionMode.isGreeter && GLib.getenv('NODALIX_SHELL_LEGACY_MODULES') !== '1';
        this.effects = sessionMode.isGreeter ? null : effectsSettings();
        this.effectsSignal = this.effects?.connect('changed::low-power', () => this.schedule());
        this.features = sessionMode.isGreeter ? null : featureSettings();
        if (this.features) {
            this.migrateFeatures();
            this.featureSignal = this.features.connect('changed', () => this.schedule());
        }
        Transition.setModulesIdle(() => this.whenIdle());
        this.schedule();
    }

    // Resolves once every module that may start now has been enabled.
    whenIdle() {
        if (!this.running && !this.requested)
            return Promise.resolve();
        return new Promise(resolve => this.idleWaiters.push(resolve));
    }

    waitForTransition() {
        if (this.waitingForTransition)
            return;
        this.waitingForTransition = true;
        Transition.whenSettled().then(() => {
            this.waitingForTransition = false;
            this.schedule();
        }).catch(error => logError(error, 'Nodalix Shell: waiting for the login transition failed'));
    }

    // Once per feature, so one compiled in by a later release is migrated too: a
    // feature the user had switched off as an extension stays off.
    migrateFeatures() {
        const done = new Set(this.features.get_strv('migrated'));
        const pending = [...featureKeys].filter(([, key]) => !done.has(key));
        if (!pending.length)
            return;
        const disabled = new Set(global.settings.get_strv('disabled-extensions'));
        for (const [uuid, key] of pending) {
            if (disabled.has(uuid) && this.features.get_user_value(key) === null &&
                this.features.set_boolean(key, false) === false)
                continue; // An administrator locked this key. Retry at the next login.
            done.add(key);
        }
        this.features.set_strv('migrated', [...done]);
    }

    selectedModules() {
        const ids = this.sessionMode.enabledExtensions ?? [];
        const requested = global.settings.get_boolean('disable-user-extensions')
            ? ids : [...ids, ...global.settings.get_strv('enabled-extensions')];
        const disabled = new Set(global.settings.get_strv('disabled-extensions'));
        // GDM never needs user code, preferences or video renderers.
        if (this.sessionMode.isGreeter)
            return requested.includes(greeter) && !disabled.has(greeter) ? [greeter] : [];
        const lowPower = this.effects?.get_boolean('low-power');
        const builtIn = uuid => Boolean(this.features) && featureKeys.has(uuid);
        const listed = [...new Set(requested)].filter(uuid =>
            uuid !== PHONE_LINK_ID && !builtIn(uuid) && !disabled.has(uuid) &&
            !(lowPower && OPTIONAL_EFFECTS.has(uuid)) && managesModule(uuid));
        // The lock screen never needs desktop-only features, including
        // their packaged copies when the emergency switch is active.
        if (this.sessionMode.isLocked)
            return listed.filter(uuid => !featureKeys.has(uuid));
        const own = [...featureKeys].filter(([uuid, key]) => builtIn(uuid) && this.features.get_boolean(key));
        return [...listed, ...own.map(([uuid]) => uuid)];
    }

    supportsSession(record) {
        const modes = record.metadata['session-modes'] ?? ['user'];
        return modes.includes(this.sessionMode.currentMode) || modes.includes(this.sessionMode.parentMode);
    }

    schedule() {
        this.requested = true;
        if (this.running || this.stopped)
            return;
        this.running = true;
        this.reconcile().finally(() => {
            this.running = false;
            if (this.requested && !this.stopped)
                this.schedule();
            else
                this.idleWaiters.splice(0).forEach(resolve => resolve());
        }).catch(error => logError(error, 'Nodalix Shell module reconciliation failed'));
    }

    async reconcile() {
        // Loading modules blocks the shell's main loop: the login cover gets its
        // frame first (it hides the loading anyway).
        await Transition.whenFirstFrame();
        if (this.stopped)
            return;
        this.requested = false;
        const desired = this.selectedModules();
        for (const [uuid, record] of [...records].reverse()) {
            if (!desired.includes(uuid) || !this.supportsSession(record))
                this.disable(record);
        }
        for (const uuid of desired) {
            if (this.stopped || this.requested)
                return;
            if (records.has(uuid))
                continue;
            if (AFTER_TRANSITION.has(uuid) && !Transition.settled()) {
                this.waitForTransition();
                continue;
            }
            await this.enable(uuid);
        }
    }

    async enable(uuid) {
        let record;
        const started = Date.now();
        try {
            const dir = this.nativeGreeter && uuid === greeter
                ? featureRoot.get_child(uuid) : moduleDirectory(uuid, Boolean(this.features));
            if (!dir)
                return;
            const compiled = dir.has_uri_scheme('resource');
            const metadata = loadExtensionMetadata(uuid, dir);
            record = {
                uuid, dir, metadata, path: dir.get_path() ?? dir.get_uri(), type: ExtensionType.SYSTEM,
                state: ExtensionState.ACTIVATING, sessionModes: metadata['session-modes'] ?? ['user'],
                error: '', enabled: true, hasUpdate: false, canChange: false,
                hasPrefs: !compiled && dir.get_child('prefs.js').query_exists(null),
            };
            if (!this.supportsSession(record))
                return;
            const {default: Component} = await import(dir.get_child('extension.js').get_uri());
            if (this.stopped || this.requested)
                return;
            record.stateObj = new Component({...metadata, dir, path: record.path});
            records.set(uuid, record);
            // The compiled features share the shell theme. Only packaged
            // modules have separate stylesheets to probe and load.
            if (!compiled)
                this.extensionManager._loadExtensionStylesheet(record);
            await record.stateObj.enable();
            if (this.stopped || records.get(uuid) !== record)
                return;
            if (!this.supportsSession(record)) {
                this.disable(record);
                return;
            }
            record.state = ExtensionState.ACTIVE;
            this.extensionManager.emit('extension-state-changed', record);
            console.info(`Nodalix Shell module active: ${uuid}`);
            Transition.trace(`module ${uuid} ready in ${Date.now() - started} ms`);
        } catch (error) {
            if (record && records.get(uuid) === record)
                this.disable(record);
            logError(error, `Nodalix Shell module failed: ${uuid}`);
        }
    }

    disable(record) {
        try {
            if (this.stopped && typeof record.stateObj.shutdown === 'function')
                record.stateObj.shutdown();
            else
                record.stateObj.disable();
        } catch (error) {
            logError(error, `Nodalix Shell module cleanup failed: ${record.uuid}`);
        } finally {
            try {
                this.extensionManager._unloadExtensionStylesheet(record);
            } catch (error) {
                logError(error, `Nodalix Shell stylesheet cleanup failed: ${record.uuid}`);
            }
            record.enabled = false;
            record.state = ExtensionState.INACTIVE;
            records.delete(record.uuid);
            try {
                this.extensionManager.emit('extension-state-changed', record);
            } catch (error) {
                logError(error, `Nodalix Shell state notification failed: ${record.uuid}`);
            }
        }
    }

    reloadStyles() {
        for (const record of records.values()) {
            if (!/-(dark|light)\.css$/.test(record.stylesheet?.get_path() ?? ''))
                continue;
            try {
                this.extensionManager._unloadExtensionStylesheet(record);
                this.extensionManager._loadExtensionStylesheet(record);
            } catch (error) {
                logError(error, `Nodalix Shell stylesheet reload failed: ${record.uuid}`);
            }
        }
    }

    destroy() {
        this.stopped = true;
        this.idleWaiters.splice(0).forEach(resolve => resolve());
        for (const id of this.settingsSignals)
            global.settings.disconnect(id);
        this.sessionMode.disconnect(this.sessionSignal);
        if (this.effectsSignal)
            this.effects.disconnect(this.effectsSignal);
        if (this.featureSignal)
            this.features.disconnect(this.featureSignal);
        St.Settings.get().disconnect(this.colorSignal);
        for (const record of [...records.values()].reverse())
            this.disable(record);
    }
}
