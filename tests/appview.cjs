// Test the shell module without a display server. Only GLib's environment is mocked.
const assert = require('node:assert/strict');
const {register} = require('node:module');
const {pathToFileURL} = require('node:url');
register('./shell-loader.mjs', pathToFileURL(__filename));

async function main() {
    let legacy = false;
    const GLib = {getenv(key) {
        assert.equal(key, 'NODALIX_SHELL_LEGACY_MODULES');
        return legacy ? '1' : null;
    }};
    globalThis.shellMocks = new Map([['GLib', GLib]]);
    const {resolveIds, redisplay} = await import('../gnome/nodalix-shell/appview.js');
    legacy = true;
    const recovery = await import('../gnome/nodalix-shell/appview.js?legacy');
    legacy = false;
    checkPicker(resolveIds, redisplay, recovery);
}

function checkPicker(resolveIds, redisplay, recovery) {
    const apps = new Map();
    const system = {lookup_app: id => apps.get(id) ?? null};
    const files = 'os.nodalix.Archivador.desktop';
    const old = 'org.gnome.Nautilus.desktop';
    const weather = 'org.gnome.Weather.desktop';
    const time = 'os.nodalix.Weather.desktop';
    const vista = 'os.nodalix.Vista.desktop';
    const ids = Object.freeze([old, files, weather, 'unknown', 'org.gnome.Loupe.desktop',
        'org.gnome.Papers.desktop']);
    assert.deepEqual(resolveIds(ids, system), ids);
    for (const id of [files, time, vista])
        apps.set(id, {});
    assert.deepEqual(resolveIds(ids, system), [files, time, 'unknown', vista]);

    const desktop = (id, command, hidden = true, dir = '/usr/share/applications/') => ({
        get_app_info: () => ({
            get_filename: () => dir + id,
            get_executable: () => command,
            get_nodisplay: () => hidden,
        }),
    });
    apps.set(weather, desktop(weather, 'gnome-weather'));
    for (const original of [desktop(old, 'nautilus'), desktop(old, 'nodalix-archivador', false),
        desktop(old, 'nodalix-archivador', true, '/home/test/.local/share/applications/'),
        {get_app_info: () => null}]) {
        apps.set(old, original);
        assert.deepEqual(resolveIds(ids, system), [old, files, weather, 'unknown', vista]);
    }
    apps.set(old, desktop(old, 'nodalix-archivador'));
    assert.deepEqual(resolveIds(ids, system), [files, weather, 'unknown', vista]);
    assert.equal(recovery.resolveIds(ids, system), ids);
    assert.equal(recovery.redisplay({}, system), false);
    assert.equal(redisplay({_placeholder: {}}, system), false);
    assert.equal(redisplay({}, system), false);

    const events = [];
    const icon = (id, name = id) => ({id, name, destroy: () => events.push(['destroy', id])});
    const fileIcon = icon(files);
    const map = icon('Map');
    const pages = Object.freeze([
        Object.freeze({[old]: {position: 0}, Map: {position: 1}, B: {position: -1}}),
        Object.freeze({[files]: {position: 2}, Map: {position: 3}}),
    ]);
    const view = {
        _pageManager: {pages},
        _orderedItems: [fileIcon, icon('removed'), map],
        _loadApps: () => [icon('B'), fileIcon, map, icon('A')],
        _grid: {nPages: 2, itemsPerPage: 3, getItemPosition: item => item === map ? [0, 1] : [0, 0]},
        _moveItem: (item, p, n) => events.push(['move', item.id, p, n]),
        _addItem: (item, p, n) => events.push(['add', item.id, p, n]),
        _removeItem: item => events.push(['remove', item.id]),
        emit: signal => events.push([signal]),
    };
    assert.equal(redisplay(view, system), true);
    assert.deepEqual(events.splice(0), [
        ['remove', 'removed'], ['destroy', 'removed'], ['move', files, 1, 2],
        ['add', 'A', 1, -1], ['add', 'B', 1, -1], ['view-loaded'],
    ]);
    view._orderedItems = [];
    view._pageManager.pages = [pages[0]];
    view._grid.nPages = 1;
    assert.equal(redisplay(view, system), true);
    assert.deepEqual(events.splice(0), [
        ['add', files, 0, 0], ['add', 'Map', 0, 1],
        ['add', 'A', -1, -1], ['add', 'B', -1, -1], ['view-loaded'],
    ]);

    // Removing all the launchers on earlier pages must not leave an invalid
    // destination. Reinstating them should reveal the original saved positions.
    const saved = Object.freeze([
        Object.freeze({gone: {position: 0}}), Object.freeze({}),
        Object.freeze({[old]: {position: 0}}), Object.freeze({hidden: {position: 0}}),
        Object.freeze({Map: {position: 0}}),
    ]);
    view._pageManager.pages = saved;
    view._grid.nPages = 0;
    view._loadApps = () => [map, fileIcon];
    assert.equal(redisplay(view, system), true);
    assert.deepEqual(events.splice(0), [
        ['add', files, 0, 0], ['add', 'Map', 1, 0], ['view-loaded'],
    ]);
    view._loadApps = () => [map, icon('hidden'), icon('gone'), fileIcon];
    assert.equal(redisplay(view, system), true);
    assert.deepEqual(events.splice(0), [
        ['add', 'gone', 0, 0], ['add', files, 1, 0],
        ['add', 'hidden', 2, 0], ['add', 'Map', 3, 0], ['view-loaded'],
    ]);

    delete view._pageManager;
    view._apps = [];
    view._grid.itemsPerPage = 2;
    view._loadApps = () => [icon('Z'), icon('A'), fileIcon];
    assert.equal(redisplay(view, system), true);
    assert.deepEqual(events.splice(0), [
        ['add', 'Z', 0, 0], ['add', 'A', 0, 1], ['add', files, 1, 0], ['view-loaded'],
    ]);

    // A stable grid should do no actor moves. Read every saved position just once.
    let reads = 0;
    const grid = Array.from({length: 1200}, (_, i) => icon(String(i)));
    view._pageManager = {pages: Array.from({length: 60}, (_, p) =>
        Object.fromEntries(grid.slice(p * 20, p * 20 + 20).map((item, i) =>
            [item.id, {get position() { reads++; return i; }}])))};
    view._grid.itemsPerPage = 20;
    view._grid.getItemPosition = item => [Math.floor(Number(item.id) / 20), Number(item.id) % 20];
    view._orderedItems = grid;
    view._loadApps = () => grid.slice().reverse();
    assert.equal(redisplay(view, system), true);
    assert.equal(reads, grid.length);
    assert.deepEqual(events, [['view-loaded']]);
}

main().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
