// A top-level menu-bar button in the panel with a shell PopupMenu, shared by
// all three menu sources so they render and behave identically.
//
// Menus are described by item specs:
//   {separator: true}
// | {label, enabled?, ornament?, key?, onActivate?, children?: spec[]}
// setItems() also accepts a function returning specs, re-evaluated every time
// the menu opens. The dynamic Window menu uses that.

import Clutter from 'gi://Clutter';
import GObject from 'gi://GObject';
import St from 'gi://St';

import {ensureActorVisibleInScrollView} from 'resource:///org/gnome/shell/misc/animationUtils.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import * as Appearance from './appearance.js';
import {translateLabel} from './translations.js';

// The items of a popup live in a section that scrolls: a PopupMenu does not
// scroll by itself, so a long menu ran off the bottom of the screen.
class ScrollingSection extends PopupMenu.PopupMenuSection {
	constructor() {
		super();
		this.scrollView = new St.ScrollView({
			style_class: 'global-menu-scroll',
			hscrollbar_policy: St.PolicyType.NEVER,
			vscrollbar_policy: St.PolicyType.AUTOMATIC,
			overlay_scrollbars: true,
			child: this.box,
		});
		this.actor = this.scrollView;
		this.actor._delegate = this;
	}
}

export const MenuBarButton = GObject.registerClass(
class MenuBarButton extends PanelMenu.Button {
	_init(label, params = {}) {
		super._init(0.0, params.appName && label !== 'Desktop' ? label : translateLabel(label));

		this._titleLabel = new St.Label({
			text: params.appName && label !== 'Desktop' ? label : translateLabel(label),
			y_align: Clutter.ActorAlign.CENTER,
			style_class: 'panel-button-label',
		});
		this.add_child(this._titleLabel);

		// Marks our buttons for panelBar.js and, among them, the app-name
		// button for appearance.js
		this._globalMenuButton = true;
		this._globalMenuAppName = !!params.appName;
		this.menu.actor.add_style_class_name('global-menu-popup');
		this._section = new ScrollingSection();
		this.menu.addMenuItem(this._section);

		this._itemsSource = null;
		this.menu.connect('open-state-changed', (menu, open) => {
			if (open) {
				if (typeof this._itemsSource === 'function')
					this._rebuild(this._itemsSource());
				this._section.scrollView.vadjustment.value = 0;
				this._fitToMonitor();
				Appearance.onMenuOpened(this);
				params.onOpen?.(this);
			} else {
				params.onClose?.(this);
			}
		});

		Appearance.registerButton(this);
	}

	/** The section that holds the menu's items. */
	get itemsMenu() {
		return this._section;
	}

	// PanelMenu limits the popup to the primary monitor, but a mirrored button
	// opens it on another one: measure from the button that opened it.
	_fitToMonitor() {
		const source = this.menu.sourceActor;
		const workArea = Main.layoutManager.getWorkAreaForMonitor(
			Main.layoutManager.findIndexForActor(source));
		const [, y] = source.get_transformed_position();
		const [, height] = source.get_transformed_size();
		const below = Number.isFinite(y + height) ? Math.max(workArea.y, y + height) : workArea.y;
		const actor = this.menu.actor;
		const margins = actor.margin_top + actor.margin_bottom +
			actor.get_theme_node().get_length('-boxpointer-gap');
		const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
		actor.style = `max-height: ${Math.floor((workArea.y + workArea.height - below - margins) / scale)}px;`;
	}

	_scrollOnKeyFocus(item) {
		item.connect('key-focus-in', () => {
			// Hovering also focuses an item; only the keyboard moves the list.
			if (!item.hover)
				ensureActorVisibleInScrollView(this._section.scrollView, item);
		});
	}

	setLabel(text) {
		this._titleLabel.text = this._globalMenuAppName && text !== 'Desktop' ? text : translateLabel(text);
	}

	setItems(items) {
		this._itemsSource = items;
		if (typeof items === 'function') {
			// Building now would pay for a menu that may never open, since
			// it is rebuilt on open anyway. But PopupMenu.open() refuses to
			// open an empty menu, and it refuses before emitting
			// open-state-changed where the real items get built, so keep a
			// placeholder in it. The rebuild replaces it in the same frame,
			// before anything is painted.
			this._section.removeAll();
			this._section.addMenuItem(new PopupMenu.PopupMenuItem(''));
		} else {
			this._rebuild(items);
		}
	}

	_rebuild(specs) {
		this._section.removeAll();
		this._buildInto(specs, this._section);
	}

	_buildInto(specs, parentMenu) {
		for (const spec of specs) {
			if (spec.separator) {
				parentMenu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
			} else if (spec.children) {
				const subMenu = new PopupMenu.PopupSubMenuMenuItem(translateLabel(spec.label));
				if (spec.enabled === false)
					subMenu.setSensitive(false);
				if (spec.key)
					subMenu._globalMenuKey = spec.key;
				// The popup scrolls as a whole. A submenu that also scrolled by
				// itself would be squeezed to nothing inside it.
				subMenu.menu._needsScrollbar = () => false;
				this._buildInto(spec.children, subMenu.menu);
				this._scrollOnKeyFocus(subMenu);
				parentMenu.addMenuItem(subMenu);
			} else {
				const item = new PopupMenu.PopupMenuItem(translateLabel(spec.label));
				if (spec.enabled === false)
					item.setSensitive(false);
				if (spec.ornament !== undefined)
					item.setOrnament(spec.ornament);
				if (spec.key)
					item._globalMenuKey = spec.key;
				if (spec.onActivate)
					item.connect('activate', spec.onActivate);
				this._scrollOnKeyFocus(item);
				parentMenu.addMenuItem(item);
			}
		}
	}
});
