// Native Phone Link Quick Settings, formerly nodalix-connect@getnodalia.com.
// It is compiled into GNOME Shell's own JavaScript resources.
import Gio from 'gi://Gio';
import GioUnix from 'gi://GioUnix';
import GObject from 'gi://GObject';
import * as QuickSettings from 'resource:///org/gnome/shell/ui/quickSettings.js';

const PhoneToggle = GObject.registerClass(
    {GTypeName: 'NodalixShellPhoneToggle'},
    class PhoneToggle extends QuickSettings.QuickToggle {
        constructor(notifyError, sessionMode) {
            super({title: 'Enlace móvil', iconName: 'phone-symbolic', toggleMode: false});
            this.connect('clicked', () => {
                if (sessionMode.isLocked || sessionMode.isGreeter || !sessionMode.allowSettings)
                    return;
                const app = GioUnix.DesktopAppInfo.new('com.nodalix.PhoneLink.desktop');
                if (app)
                    app.launch([], global.create_app_launch_context(0, -1));
                else
                    notifyError('Enlace móvil', 'No se encuentra la aplicación de Nodalix');
            });
        }
    });

export class NodalixConnect {
    constructor(quickSettings, notifyError, sessionMode) {
        const indicator = new QuickSettings.SystemIndicator();
        this._toggle = new PhoneToggle(notifyError, sessionMode);
        indicator.quickSettingsItems.push(this._toggle);
        quickSettings.addExternalIndicator(indicator);

        this._session = sessionMode;
        this._sessionSignal = sessionMode.connect('updated', () => this._sync());
        this._sync();
    }

    _sync() {
        const session = this._session;
        this._toggle.visible = session.allowSettings && !session.isLocked && !session.isGreeter;
        if (!this._toggle.visible) {
            this._unwatch();
            this._toggle.subtitle = null;
            return;
        }
        if (this._watchId)
            return;
        // The shell only reflects the service state; Bluetooth stays in Phone Link.
        this._watchId = Gio.bus_watch_name(
            Gio.BusType.SESSION,
            'com.gabriel.iphonebridge',
            Gio.BusNameWatcherFlags.NONE,
            () => {
                if (this._toggle)
                    this._toggle.subtitle = 'Servicio activo';
            },
            () => {
                if (this._toggle)
                    this._toggle.subtitle = 'Servicio desconectado';
            });
    }

    _unwatch() {
        if (this._watchId) {
            Gio.bus_unwatch_name(this._watchId);
            this._watchId = 0;
        }
    }

    destroy() {
        this._session.disconnect(this._sessionSignal);
        this._unwatch();
        // Quick Settings owns and destroys the actors during Shell shutdown.
        this._toggle = null;
    }
}
