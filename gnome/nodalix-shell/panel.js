// SPDX-License-Identifier: GPL-3.0-or-later
// Nodalix clock menu. One short-lived request for all visible monitors.
// No D-Bus service, location permission, polling or forecast parsing in Shell.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Shell from 'gi://Shell';
import St from 'gi://St';

const HELPER = '/usr/lib/nodalix/weather-panel';
const APP = 'os.nodalix.Weather.desktop';
const SCHEMA = 'os.nodalix.shell.panel';

// Most new users have not picked a place yet. Probe asynchronously (the
// home directory may be on a network) and avoid spawning an idle application.
function readForecast(done) {
    const file = Gio.File.new_for_path(GLib.build_filenamev([
        GLib.get_user_config_dir(), 'nodalix', 'weather.ini',
    ]));
    const probe = new Gio.Cancellable();
    let cancel = null;
    file.query_info_async('standard::type', Gio.FileQueryInfoFlags.NONE,
        GLib.PRIORITY_DEFAULT, probe, (source, result) => {
            try {
                const info = source.query_info_finish(result);
                if (probe.is_cancelled())
                    return;
                if (info.get_file_type() !== Gio.FileType.REGULAR) {
                    done(null);
                    return;
                }
                cancel = startHelper(done);
            } catch (error) {
                if (!probe.is_cancelled())
                    done(error.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.NOT_FOUND)
                        ? {status: 'empty'} : null);
            }
        });
    return () => {
        probe.cancel();
        cancel?.();
    };
}

function startHelper(done) {
    const child = Gio.Subprocess.new([HELPER, '--clock'],
        Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_SILENCE);
    let live = true;
    const timeout = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, 25, () => {
        live = false;
        child.force_exit();
        done(null);
        return GLib.SOURCE_REMOVE;
    });
    child.communicate_utf8_async(null, null, (source, result) => {
        let data = null;
        try {
            const [, stdout] = source.communicate_utf8_finish(result);
            if (source.get_successful() && stdout && stdout.length < 8192)
                data = JSON.parse(stdout);
        } catch {
            // A failed helper must not take the rest of the clock menu with it.
        }
        if (live) {
            live = false;
            GLib.Source.remove(timeout);
            done(data);
        }
    });
    return () => {
        if (live) {
            live = false;
            GLib.Source.remove(timeout);
            child.force_exit();
        }
    };
}

// Keep a result only while at least one menu is open. An old callback cannot
// publish to another session or clear a request that replaced it.
export class ClockFeed {
    constructor(read) {
        this.read = read;
        this.watchers = new Set();
        this.request = null;
    }

    watch(draw) {
        this.watchers.add(draw);
        if (!this.request) {
            const request = {};
            this.request = request;
            const finish = value => {
                if (this.request !== request)
                    return;
                request.value = value;
                for (const watcher of this.watchers)
                    watcher(value);
            };
            try {
                request.cancel = this.read(finish);
            } catch {
                finish(null);
            }
        } else if ('value' in this.request) {
            draw(this.request.value);
        }
        return () => {
            if (!this.watchers.delete(draw) || this.watchers.size)
                return;
            const request = this.request;
            this.request = null;
            request.cancel?.();
        };
    }
}

const feed = new ClockFeed(readForecast);

function forecasts(data) {
    if (data?.status !== 'ok' || typeof data.name !== 'string' ||
        typeof data.note !== 'string' || typeof data.credit !== 'string' ||
        !Array.isArray(data.hours) || data.hours.length < 1 || data.hours.length > 5)
        return null;
    const valid = hour => hour && typeof hour.icon === 'string' &&
        typeof hour.time === 'string' && typeof hour.temperature === 'string' &&
        /^weather-[a-z-]+-symbolic$/.test(hour.icon) &&
        typeof hour.description === 'string' && /^\d{2}:\d{2}$/.test(hour.time) &&
        /^-?\d{1,3}°$/.test(hour.temperature);
    return data.hours.every(valid) ? data.hours : null;
}

function render(button, box, data) {
    box.destroy_all_children();
    const hours = forecasts(data);
    let title = _('Weather');
    if (data?.status === 'empty')
        title = _('Select Weather Location…');
    else if (data?.status === 'loading')
        title = _('Loading…');
    else if (!hours)
        title = _('Weather Information Unavailable');

    const header = new St.BoxLayout({style_class: 'weather-header-box'});
    header.add_child(new St.Label({style_class: 'weather-header', text: title, x_expand: true}));
    box.add_child(header);
    button.accessible_name = title;
    if (!hours)
        return;

    header.add_child(new St.Label({style_class: 'weather-header location', text: data.name}));
    const layout = new Clutter.GridLayout({orientation: Clutter.Orientation.VERTICAL});
    const grid = new St.Widget({style_class: 'weather-grid', layout_manager: layout});
    layout.hookup_style(grid);
    box.add_child(grid);
    const rtl = grid.text_direction === Clutter.TextDirection.RTL;
    const spoken = [title, data.name, data.note];
    hours.forEach(({time, icon, temperature, description}, index) => {
        const col = rtl ? hours.length - index - 1 : index;
        const xAlign = Clutter.ActorAlign.CENTER;
        layout.attach(new St.Label({
            style_class: 'weather-forecast-time', text: time, x_align: xAlign,
        }), col, 0, 1, 1);
        layout.attach(new St.Icon({
            style_class: 'weather-forecast-icon', icon_name: icon, x_align: xAlign, x_expand: true,
        }), col, 1, 1, 1);
        layout.attach(new St.Label({
            style_class: 'weather-forecast-temp', text: temperature, x_align: xAlign,
        }), col, 2, 1, 1);
        spoken.push([time, description, temperature].join(' '));
    });
    if (data.note)
        box.add_child(new St.Label({style_class: 'weather-header', text: data.note}));
    box.add_child(new St.Label({style_class: 'weather-forecast-time', text: data.credit}));
    button.accessible_name = spoken.filter(Boolean).join(', ');
}

export function clockWeather(session, close, legacy) {
    if (session.isGreeter)
        return new St.Widget({visible: false});
    const schema = Gio.SettingsSchemaSource.get_default()?.lookup(SCHEMA, true);
    if (GLib.getenv('NODALIX_SHELL_LEGACY_MODULES') === '1' ||
        !schema?.has_key('weather') || !GLib.file_test(HELPER, GLib.FileTest.IS_EXECUTABLE))
        return legacy();

    const settings = new Gio.Settings({settings_schema: schema});
    const box = new St.BoxLayout({
        style_class: 'weather-box', orientation: Clutter.Orientation.VERTICAL, x_expand: true,
    });
    const button = new St.Button({
        style_class: 'weather-button nodalix-weather', can_focus: true, x_expand: true, child: box,
    });
    const allowed = () => !session.isLocked && !session.isGreeter &&
        session.allowSettings && settings.get_boolean('weather');
    let unwatch = null;
    let destroyed = false;
    const stop = () => {
        unwatch?.();
        unwatch = null;
    };
    const sync = () => {
        if (destroyed)
            return;
        button.visible = allowed();
        if (!button.mapped || !button.visible) {
            stop();
            render(button, box, {status: 'loading'});
        } else if (!unwatch) {
            unwatch = feed.watch(data => {
                if (button.mapped && allowed())
                    render(button, box, data);
            });
        }
    };
    button.connect('clicked', () => {
        if (destroyed || !allowed())
            return;
        const app = Shell.AppSystem.get_default().lookup_app(APP);
        if (app) {
            close();
            app.activate();
        }
    });
    button.connect('destroy', () => {
        destroyed = true;
        stop();
    });
    button.connect('notify::mapped', sync);
    session.connectObject('updated', sync, button);
    settings.connectObject('changed::weather', sync, button);
    sync();
    return button;
}
