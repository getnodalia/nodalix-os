"""The global menu's popups stay inside their monitor and can be scrolled."""

from pathlib import Path
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[1]
MODULE = ROOT / 'gnome/extensions/global-menu@unmade.space'

# Loads menuBarButton.js and nativeMenu.js with their imports replaced by stubs.
HARNESS = r'''
const fs = require('fs'), assert = require('assert');
const load = (file, name, stubs) => {
    const text = fs.readFileSync(file, 'utf8')
        .replace(/^import .*;$/gm, '').replace(/^export /gm, '');
    return new Function(...Object.keys(stubs), `${text}\nreturn ${name};`)(...Object.values(stubs));
};

class Section {
    constructor() { this.box = {}; this.actor = this.box; this.items = []; }
    addMenuItem(item) { this.items.push(item); }
    removeAll() { this.items = []; }
    _getMenuItems() { return this.items; }
}
class Item {
    constructor(label) { this.label = label; this.handlers = {}; this.hover = false; }
    connect(signal, handler) { this.handlers[signal] = handler; }
    setSensitive(value) { this.sensitive = value; }
    setOrnament() {}
}
class Separator {}
class SubItem extends Item {
    constructor(label) { super(label); this.menu = new Section(); this.menu._needsScrollbar = () => true; }
}
const PopupMenu = {PopupMenuSection: Section, PopupMenuItem: Item,
    PopupSeparatorMenuItem: Separator, PopupSubMenuMenuItem: SubItem};

const sourceActor = (monitor, y, height) => ({monitor,
    get_transformed_position: () => [0, y], get_transformed_size: () => [60, height]});

class Button {
    _init() {
        this.menu = {items: [], handlers: {}, sourceActor: sourceActor(0, 0, 32),
            addMenuItem(item) { this.items.push(item); },
            connect(signal, handler) { this.handlers[signal] = handler; },
            actor: {add_style_class_name() {}, margin_top: 0, margin_bottom: 0, style: '',
                get_theme_node: () => ({get_length: () => 4})}};
    }
    add_child() {}
}

const areas = [{y: 0, height: 900}, {y: 0, height: 600}];
const shown = [];
let scale = 1;
const MenuBarButton = load(process.argv[1] + '/menuBarButton.js', 'MenuBarButton', {
    Clutter: {ActorAlign: {CENTER: 0}},
    GObject: {registerClass: cls => cls},
    St: {Label: class {}, PolicyType: {NEVER: 'never', AUTOMATIC: 'automatic'},
        ScrollView: class { constructor(props) { Object.assign(this, props); this.vadjustment = {value: 0}; } },
        ThemeContext: {get_for_stage: () => ({scale_factor: scale})}},
    ensureActorVisibleInScrollView: (view, actor) => shown.push(actor.label),
    Main: {layoutManager: {findIndexForActor: actor => actor.monitor,
        getWorkAreaForMonitor: index => areas[index]}},
    PanelMenu: {Button}, PopupMenu,
    Appearance: {registerButton() {}, onMenuOpened() {}},
    translateLabel: label => label,
    global: {stage: {}},
});

const button = new MenuBarButton();
button._init('Ver');
button.setItems(() => [{label: 'Guias', children: [{label: 'Ocultar'}]},
    {separator: true}, {label: 'Contorno', key: 'a'}]);
const section = button.itemsMenu;
const open = () => button.menu.handlers['open-state-changed'](button.menu, true);

// The popup holds one section that scrolls, and the items live in it.
assert.deepStrictEqual(button.menu.items, [section]);
assert.equal(section.actor, section.scrollView);
assert.equal(section.scrollView.child, section.box);
assert.equal(section.scrollView.vscrollbar_policy, 'automatic');
assert.equal(section.items.length, 1, 'a placeholder lets an unbuilt menu open');

section.scrollView.vadjustment.value = 500;
open();
assert.equal(section.items.length, 3);
assert.equal(section.scrollView.vadjustment.value, 0, 'a reopened menu starts at the top');
assert.equal(button.menu.actor.style, 'max-height: 864px;');

// A mirrored button on a smaller monitor: the limit comes from that monitor.
button.menu.sourceActor = sourceActor(1, 0, 32);
open();
assert.equal(button.menu.actor.style, 'max-height: 564px;');
scale = 2;
open();
assert.equal(button.menu.actor.style, 'max-height: 282px;');
scale = 1;
// A button that has no allocation yet must not produce "NaNpx".
button.menu.sourceActor = sourceActor(1, NaN, NaN);
open();
assert.equal(button.menu.actor.style, 'max-height: 596px;');

const [submenu, , item] = section.items;
assert.equal(submenu.menu._needsScrollbar(), false, 'a submenu never scrolls by itself');
item.hover = true;
item.handlers['key-focus-in']();
assert.deepStrictEqual(shown, [], 'hovering does not move the list');
item.hover = false;
item.handlers['key-focus-in']();
submenu.menu.items[0].handlers['key-focus-in']();
assert.deepStrictEqual(shown, ['Contorno', 'Ocultar']);

// State updates from the app reach the items inside the section.
const NativeMenu = load(process.argv[1] + '/nativeMenu.js', 'NativeMenu', {
    GLib: {}, PopupMenu: {Ornament: {}}, MenuBarButton, addBarButton() {},
});
item._globalMenuKey = 'a';
const native = new NativeMenu({}, 'test');
native._buttons = [button];
native._applyState([{label: 'Contorno', key: 'a', enabled: false}]);
assert.equal(item.sensitive, false);
'''


class GlobalMenuTests(unittest.TestCase):
    def test_long_menus_scroll_inside_their_monitor(self):
        result = subprocess.run(['node', '-e', HARNESS, str(MODULE)],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)


if __name__ == '__main__':
    unittest.main()
