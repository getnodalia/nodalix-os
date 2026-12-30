// SPDX-License-Identifier: GPL-3.0-or-later
// Nodalix application picker. The host owns actors, parental controls and DnD.
import GLib from 'gi://GLib';

const legacy = GLib.getenv('NODALIX_SHELL_LEGACY_MODULES') === '1';

// Only these three aliases are installed by nodalix-native-apps. A real copy
// of the previous app (including a per-user override) always takes priority.
const replacements = new Map([
    ['org.gnome.Nautilus.desktop', ['Archivador', 'nodalix-archivador']],
    ['org.gnome.Settings.desktop', ['Settings', 'nodalix-settings']],
    ['org.gnome.SystemMonitor.desktop', ['Monitor', 'nodalix-monitor']],
    ['org.gnome.Calculator.desktop', ['Calculator']],
    ['org.gnome.TextEditor.desktop', ['Editor']],
    ['org.gnome.Console.desktop', ['Terminal']],
    ['com.mitchellh.ghostty.desktop', ['Terminal']],
    ['org.gnome.Maps.desktop', ['Maps']],
    ['org.gnome.Calendar.desktop', ['Calendar']],
    ['org.gnome.Weather.desktop', ['Weather']],
    ['org.gnome.Papers.desktop', ['Vista']],
    ['org.gnome.Loupe.desktop', ['Vista']],
    ['org.gnome.Showtime.desktop', ['Vista']],
]);

function resolveId(id, system) {
    const replacement = replacements.get(id);
    if (!replacement)
        return id;

    const [name, executable] = replacement;
    const original = system.lookup_app(id);
    if (original) {
        const info = original.get_app_info();
        if (!executable || info?.get_filename() !== '/usr/share/applications/' + id ||
            info.get_executable() !== executable || !info.get_nodisplay())
            return id;
    }

    const target = 'os.nodalix.' + name + '.desktop';
    return system.lookup_app(target) ? target : id;
}

// Never rewrite dconf at startup. Reloaded when installed applications change.
export function resolveIds(ids, system) {
    if (legacy)
        return ids;
    return [...new Set(ids.map(id => resolveId(id, system)))];
}

function pagePositions(pages, system) {
    const positions = new Map();
    const inherited = new Map();
    for (const [page, entries] of pages.entries()) {
        for (const [id, slot] of Object.entries(entries)) {
            const position = slot?.position;
            if (!Number.isInteger(position) || position < 0)
                continue;
            const key = resolveId(id, system);
            const index = key === id ? positions : inherited;
            if (!index.has(key))
                index.set(key, [page, position]);
        }
    }
    // A user may already have placed the replacement on another page.
    for (const [id, slot] of inherited) {
        if (!positions.has(id))
            positions.set(id, slot);
    }
    return positions;
}

function compare(a, b) {
    if (!a.slot && !b.slot)
        return a.icon.name.localeCompare(b.icon.name);
    if (!a.slot || !b.slot)
        return a.slot ? -1 : 1;
    return a.slot[0] - b.slot[0] || a.slot[1] - b.slot[1];
}

export function redisplay(view, system) {
    // The live drag placeholder has transient coordinates, owned by the host.
    if (legacy || view._placeholder)
        return false;
    const pages = view._pageManager?.pages;
    const folder = !pages && Array.isArray(view._apps);
    if (!Array.isArray(pages) && !folder)
        return false;
    const size = view._grid.itemsPerPage;
    if (folder && !(size > 0))
        return false;

    const before = new Map(view._orderedItems.map(icon => [icon.id, icon]));
    // _loadApps applies visibility rules and returns folder icons in user order.
    const icons = view._loadApps();
    const positions = folder ? null : pagePositions(pages, system);
    const entries = icons.map((icon, i) => ({
        icon,
        slot: folder ? [Math.floor(i / size), i % size] : positions.get(icon.id),
    }));
    if (!folder) {
        entries.sort(compare);
        // Favourites, parental controls and retired packages can leave entire
        // saved pages empty. IconGrid only accepts the next page, never a gap.
        // Compact visible pages only, without modifying the saved layout.
        let savedPage = -1;
        let visiblePage = -1;
        for (const entry of entries) {
            if (!entry.slot)
                break;
            const [page, position] = entry.slot;
            if (page !== savedPage) {
                savedPage = page;
                visiblePage++;
            }
            entry.slot = [visiblePage, position];
        }
    }

    const remaining = new Set(icons.map(icon => icon.id));
    for (const [id, icon] of before) {
        if (!remaining.has(id)) {
            view._removeItem(icon);
            icon.destroy();
        }
    }

    for (const {icon, slot} of entries) {
        if (!before.has(icon.id)) {
            const [page, position] = slot ?? [view._grid.nPages > 1 ? 1 : -1, -1];
            view._addItem(icon, page, position);
        } else if (slot) {
            const [page, position] = view._grid.getItemPosition(icon);
            if (page !== slot[0] || position !== slot[1])
                view._moveItem(icon, ...slot);
        }
    }
    view.emit('view-loaded');
    return true;
}
