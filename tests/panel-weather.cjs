const assert = require('node:assert/strict');
const {register} = require('node:module');
const {pathToFileURL} = require('node:url');
register('./shell-loader.mjs', pathToFileURL(__filename));

class Actor {
    constructor(props) { Object.assign(this, props); }
    events = {};
    children = [];
    connect(signal, callback) { this.events[signal] = callback; }
    add_child(child) { this.children.push(child); }
    destroy_all_children() { this.children = []; }
    map(mapped) { this.mapped = mapped; this.events['notify::mapped'](); }
}
const St = {Button: Actor, BoxLayout: Actor, Label: Actor, Icon: Actor, Widget: Actor};
const Clutter = {Orientation: {}, ActorAlign: {}, TextDirection: {RTL: 1},
    GridLayout: class { hookup_style() {} attach() {} }};
let enabled = true, legacy = false, installed = true, hasFile = true;
const children = [], updated = [], changes = [], timers = new Set(), clicks = [];
const session = {allowSettings: true, connectObject(_, cb) { updated.push(cb); }};
const GLib = {getenv: () => legacy ? '1' : null, FileTest: {}, file_test: () => installed,
    get_user_config_dir: () => '/test', build_filenamev: p => p.join('/'),
    timeout_add_seconds(_, seconds, cb) { assert.equal(seconds, 25); timers.add(cb); return cb; },
    Source: {remove: id => assert(timers.delete(id))}};
const Gio = {
    SettingsSchemaSource: {get_default: () => ({lookup: () => ({has_key: () => true})})},
    Settings: class {
        connectObject(_, cb) { changes.push(cb); }
        get_boolean(key) { assert.equal(key, 'weather'); return enabled; }
    },
    FileType: {REGULAR: 1}, FileQueryInfoFlags: {}, IOErrorEnum: {NOT_FOUND: 1},
    File: {new_for_path: path => ({
        query_info_async(a, b, c, d, cb) { cb(this, {}); },
        query_info_finish() {
            assert.equal(path, '/test/nodalix/weather.ini');
            if (!hasFile)
                throw {matches: () => true};
            return {get_file_type: () => 1};
        },
    })},
    Cancellable: class {cancel() { this.off = true; } is_cancelled() { return this.off; }},
    SubprocessFlags: {},
    Subprocess: {new(args) {
        const child = {args, killed: false,
            communicate_utf8_async(a, b, cb) { this.deliver = value => cb(this, value); },
            communicate_utf8_finish(value) { return [true, value]; },
            force_exit() { this.killed = true; },
            get_successful() { return true; }};
        children.push(child);
        return child;
    }},
};
const Shell = {AppSystem: {get_default: () => ({
    lookup_app: id => ({activate: () => clicks.push(id)}),
})}};
async function main() {
    globalThis.shellMocks = new Map(Object.entries({St, Clutter, GLib, Gio, Shell}));
    globalThis._ = text => text;
    const {clockWeather, forecasts, feed} = await import('../gnome/nodalix-shell/panel.js');
    const row = {time: '12:00', temperature: '-3°', description: 'Snow', icon: 'weather-snow-symbolic'};
    const valid = {name: 'City', note: 'Saved forecast', hours: [row], status: 'ok', credit: 'MET Norway'};
    for (const hours of [[], Array(6).fill(row), [null], [{...row, icon: '/invalid/absolute-icon'}],
        [{...row, temperature: 7}], [{...row, time: 'tonight'}]])
        assert.equal(forecasts({...valid, hours}), null);
    const make = () => clockWeather(session, () => clicks.push('close'), () => 'legacy');
    session.isGreeter = true;
    assert.equal(make().visible, false);
    session.isGreeter = false;
    legacy = true;
    assert.equal(make(), 'legacy');
    legacy = false;
    installed = false;
    assert.equal(make(), 'legacy');
    installed = true;
    const a = make(), b = make();
    hasFile = false;
    a.map(true);
    assert.match(a.accessible_name, /Select Weather/);
    a.map(false);
    hasFile = true;
    assert.equal(children.length, 0);
    a.map(true);
    b.map(true);
    assert.equal(children.length, 1);
    assert.deepEqual(children[0].args, ['/usr/lib/nodalix/weather-panel', '--clock']);
    a.map(false);
    assert(!children[0].killed);
    session.isLocked = true;
    updated.forEach(cb => cb());
    assert(children[0].killed);
    assert(!b.visible);
    b.events.clicked();
    assert.deepEqual(clicks, []);
    session.isLocked = false;
    updated.forEach(cb => cb());
    children[0].deliver(JSON.stringify(valid));
    assert(!b.accessible_name.includes('City'));
    children[1].deliver(JSON.stringify(valid));
    assert.match(b.accessible_name, /City.*Saved forecast.*12:00 Snow -3°/);
    a.map(true);
    assert.equal(children.length, 2);
    assert.equal(a.accessible_name, b.accessible_name);
    a.events.clicked();
    assert.deepEqual(clicks, ['close', 'os.nodalix.Weather.desktop']);
    enabled = false;
    changes.forEach(cb => cb());
    assert(!a.visible && !b.visible);
    assert.equal(feed.watchers.size, 0);
    assert(!a.accessible_name.includes('City'));
    enabled = true;
    changes.forEach(cb => cb());
    children.at(-1).deliver('bad json');
    assert.match(a.accessible_name, /Unavailable/);
    b.events.destroy();
    for (let i = 0; i < 100; i++) {
        a.map(false);
        a.map(true);
        assert.equal(timers.size, 1);
        assert.equal(feed.watchers.size, 1);
    }
    const [timeout] = timers;
    timers.delete(timeout);
    timeout();
    assert(children.at(-1).killed);
    assert.match(a.accessible_name, /Unavailable/);
    a.events.destroy();
    assert.equal(feed.watchers.size, 0);
    assert.equal(timers.size, 0);
}

main().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
