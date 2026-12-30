#!/usr/bin/python3
"""Session service for native Nodalix Settings pages; no compositor dependency."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import shutil
import sys
import subprocess
import threading
import time

from gi.repository import Gio, GLib
sys.path.insert(0,str(Path(__file__).resolve().parent))
from wallpaper_poster import login_image_for, poster_for, signature, static_image, sync_login, xdg_directory
from wallpaper_library import WallpaperLibrary
import update_state
import automatic_updates

BUS = 'com.nodalix.Settings'
PATH = '/com/nodalix/Settings'
INTERFACE = 'com.nodalix.Settings1'
XML = '''<node><interface name="com.nodalix.Settings1">
<method name="GetUpdates"><arg type="s" direction="out"/></method>
<method name="CheckUpdates"/>
<method name="Restart"/>
<method name="StartUpdate"><arg type="s" direction="in"/></method>
<method name="SetAutomaticUpdate"><arg type="s" direction="in"/><arg type="b" direction="in"/></method>
<method name="RefreshAutomaticUpdates"/>
<method name="GetWallpapers"><arg type="s" direction="out"/></method>
<method name="GetWallpaperState"><arg type="s" direction="out"/></method>
<method name="SetWallpaper"><arg type="s" direction="in"/></method>
<method name="StopWallpaper"/>
<method name="ImportWallpapers"><arg type="as" direction="in"/><arg type="s" direction="out"/></method>
<method name="FindWallpaperDuplicates"><arg type="as" direction="out"/></method>
<method name="DeleteWallpapers"><arg type="as" direction="in"/><arg type="b" direction="in"/></method>
<method name="OptimizeWallpaper"><arg type="s" direction="in"/></method>
<method name="CancelWallpaperOptimization"/>
<method name="FavoriteWallpaper"><arg type="s" direction="in"/><arg type="b" direction="in"/></method>
<method name="SetWallpaperOption"><arg type="s" direction="in"/><arg type="i" direction="in"/></method>
<method name="GetLocalSend"><arg type="s" direction="out"/></method>
<method name="SetLocalSendOption"><arg type="s" direction="in"/><arg type="s" direction="in"/></method>
<method name="SetLocalSendEnabled"><arg type="b" direction="in"/></method>
<method name="RefreshLocalSend"/>
<method name="SetLocalSendFavorite"><arg type="s" direction="in"/><arg type="b" direction="in"/></method>
<signal name="Changed"/>
<signal name="WallpaperChanged"/>
<signal name="WallpaperCatalogChanged"/>
</interface></node>'''
KINDS = ('nodalix', 'system', 'apps', 'flatpak', 'firmware')
TITLES = {'nodalix': 'Nodalix', 'system': 'Programas y kernel', 'apps': 'Aplicaciones Nodalix',
          'flatpak': 'Aplicaciones Flatpak', 'firmware': 'Firmware'}
HANABI_UUID = 'hanabi-extension@jeffshee.github.io'


def program(name):
    return shutil.which(name, path=f'{Path.home()}/.local/bin:/usr/local/bin:/usr/bin')


def update_commands(kind):
    if kind in ('nodalix', 'system', 'firmware'):
        return [['/usr/bin/pkexec', '/usr/lib/nodalix/updates-privileged', kind]]
    if kind == 'apps':
        manager = program('nodalix-apps')
        if not manager:
            raise ValueError('No está instalado el gestor de aplicaciones Nodalix')
        return [[manager, 'update', '--all']]
    if kind == 'flatpak':
        if not program('flatpak'):
            raise ValueError('Flatpak no está instalado')
        return [['/usr/bin/python', '/usr/lib/nodalix-updater/flatpak_updates.py', 'update']]
    raise ValueError('Tipo de actualización inválido')


LOCAL_SCHEMA = 'org.gnome.shell.extensions.glocalsend'
LOCAL_OPTIONS = {'alias': str, 'download-folder': str, 'auto-accept': bool,
                 'start-on-login': bool, 'auto-disable-enabled': bool,
                 'auto-disable-minutes': int}

def localsend_settings():
    default = Gio.SettingsSchemaSource.get_default()
    schema = default.lookup(LOCAL_SCHEMA, True)
    if not schema:
        uuid = 'glocalsend@donnybeelo.github.com'
        roots = [Path(os.environ.get('XDG_DATA_HOME',str(Path.home()/'.local/share'))),
                 Path('/usr/share')]
        for root in roots:
            directory = root/'gnome-shell/extensions'/uuid/'schemas'
            if (directory/'gschemas.compiled').is_file():
                source = Gio.SettingsSchemaSource.new_from_directory(str(directory),default,False)
                schema = source.lookup(LOCAL_SCHEMA,False)
                if schema: break
    if not schema:
        raise ValueError('GLocalSend no está instalado')
    return Gio.Settings.new_full(schema,None,None)


def localsend_call(method, parameters=None):
    bus = Gio.bus_get_sync(Gio.BusType.SESSION,None)
    return bus.call_sync('com.nodalix.LocalSend','/com/nodalix/LocalSend','com.nodalix.LocalSend1',
                         method,parameters,None,Gio.DBusCallFlags.NONE,1000,None)


def localsend_snapshot():
    state={'installed':False,'ready':False,'enabled':False,'devices':[],'config':{},
           'message':'GLocalSend no está instalado'}
    try:
        prefs=localsend_settings()
        state['installed']=True
        state['config']={key:prefs.get_value(key).unpack() for key in LOCAL_OPTIONS}
        state['favorites']=prefs.get_strv('favorite-fingerprints')
        try:
            data=json.loads(localsend_call('GetStatus').unpack()[0])
            state.update(ready=True,enabled=bool(data['enabled']),devices=data['devices'])
            state['message']='Activo · '+str(len(data['devices']))+' dispositivos cercanos' if data['enabled'] else 'LocalSend desactivado'
        except GLib.Error:
            state['message']='Vuelve a iniciar sesión para conectar Ajustes y Nautilus con GLocalSend'
    except (ValueError,GLib.Error) as error:
        state['message']=str(error)
    return json.dumps(state,ensure_ascii=False)


def set_localsend_option(key,encoded):
    if key not in LOCAL_OPTIONS: raise ValueError('Opción de LocalSend no admitida')
    value=json.loads(encoded)
    if type(value) is not LOCAL_OPTIONS[key]: raise ValueError('Valor de LocalSend inválido')
    if key=='alias' and (len(value)>128 or any(ord(c)<32 for c in value)):
        raise ValueError('Nombre de dispositivo inválido')
    if key=='download-folder' and (not Path(value).is_absolute() or not Path(value).is_dir()):
        raise ValueError('Elige una carpeta de recepción existente')
    if key=='auto-disable-minutes' and not 1 <= value <= 1440:
        raise ValueError('El tiempo debe estar entre 1 y 1440 minutos')
    prefs=localsend_settings()
    # Write only the requested setting in the existing GLocalSend schema.
    if isinstance(value,bool): prefs.set_boolean(key,value)
    elif isinstance(value,int): prefs.set_int(key,value)
    else: prefs.set_string(key,value)
    Gio.Settings.sync()


def set_localsend_favorite(fingerprint,enabled):
    if not fingerprint or len(fingerprint)>256:raise ValueError('Identidad de dispositivo inválida')
    prefs=localsend_settings()
    favorites=list(prefs.get_strv('favorite-fingerprints'))
    if enabled and fingerprint not in favorites: favorites.append(fingerprint)
    if not enabled: favorites=[item for item in favorites if item!=fingerprint]
    prefs.set_strv('favorite-fingerprints',favorites)
    Gio.Settings.sync()


HANABI_SCHEMA = 'io.github.jeffshee.hanabi-extension'
RENDERER_BUS = 'io.github.jeffshee.HanabiRenderer'
WALLPAPER_OPTIONS = {
    'pause-on-maximize-or-fullscreen': (0, 1, 2),
    'enable-va': (0, 1),
    'enable-graphics-offload': (0, 1),
}

def installed_settings(schema_id):
    """Gio.Settings for a schema, or None; a missing schema must not abort the service."""
    source = Gio.SettingsSchemaSource.get_default()
    return Gio.Settings.new(schema_id) if source and source.lookup(schema_id, True) else None


def wallpaper_preferences():
    if not Gio.SettingsSchemaSource.get_default().lookup(HANABI_SCHEMA,True):
        raise ValueError('El reproductor de fondos no está instalado')
    return Gio.Settings.new(HANABI_SCHEMA)


def extension_info():
    bus=Gio.bus_get_sync(Gio.BusType.SESSION,None)
    reply=bus.call_sync('org.gnome.Shell','/org/gnome/Shell','org.gnome.Shell.Extensions',
                        'GetExtensionInfo',GLib.Variant('(s)',(HANABI_UUID,)),None,
                        Gio.DBusCallFlags.NONE,1500,None)
    return reply.unpack()[0]


def request_wallpaper(enabled):
    prefs=Gio.Settings.new('org.gnome.shell')
    desired=list(prefs.get_strv('enabled-extensions'))
    if enabled and HANABI_UUID not in desired:desired.append(HANABI_UUID)
    if not enabled:desired=[uuid for uuid in desired if uuid!=HANABI_UUID]
    prefs.set_strv('enabled-extensions',desired)
    if enabled:
        prefs.set_strv('disabled-extensions',[uuid for uuid in prefs.get_strv('disabled-extensions') if uuid!=HANABI_UUID])
    Gio.Settings.sync()


def wallpaper_snapshot():
    state={'available':False,'requested':False,'active':False,'playing':False,'path':'',
           'message':'El reproductor de fondos no está instalado'}
    try:
        prefs=wallpaper_preferences();shell=Gio.Settings.new('org.gnome.shell')
        state.update(available=True,path=prefs.get_string('video-path'),
                     requested=HANABI_UUID in shell.get_strv('enabled-extensions'))
        schema = prefs.props.settings_schema
        state['options'] = {key: int(prefs.get_value(key).unpack())
                            for key in WALLPAPER_OPTIONS if schema.has_key(key)}
        if not state['requested']:
            state['message']='Elige una miniatura para usar un fondo animado'
        else:
            effects = installed_settings('os.nodalix.shell.effects')
            if effects and effects.props.settings_schema.has_key('low-power') and effects.get_boolean('low-power'):
                state['message'] = 'Fondo animado en pausa por el modo de bajo consumo'
                return json.dumps(state, ensure_ascii=False)
            info=extension_info()
            if not info:
                state['message']='Fondo seleccionado. Cierra sesión y vuelve a entrar para activar la animación.'
            elif info.get('state') in (3,4):
                state['message']='No se pudo activar el fondo: '+str(info.get('error') or 'reproductor no compatible')
            else:
                state['message']='Activando fondo animado…'
                bus=Gio.bus_get_sync(Gio.BusType.SESSION,None)
                owner=bus.call_sync('org.freedesktop.DBus','/org/freedesktop/DBus','org.freedesktop.DBus',
                                    'NameHasOwner',GLib.Variant('(s)',(RENDERER_BUS,)),None,
                                    Gio.DBusCallFlags.NONE,1000,None).unpack()[0]
                if info.get('state')==1 and owner:
                    reply=bus.call_sync(RENDERER_BUS,'/io/github/jeffshee/HanabiRenderer',
                                        'org.freedesktop.DBus.Properties','Get',
                                        GLib.Variant('(ss)',(RENDERER_BUS,'isPlaying')),None,
                                        Gio.DBusCallFlags.NONE,1000,None)
                    playing=reply.unpack()[0]
                    if isinstance(playing,GLib.Variant):playing=playing.unpack()
                    state.update(active=True,playing=bool(playing))
                    state['message']='Reproduciendo fondo animado' if playing else 'Fondo animado en pausa'
    except (ValueError,GLib.Error) as error:
        state['message']=str(error)
    return json.dumps(state,ensure_ascii=False)


def catalog():
    return list(WallpaperLibrary().catalog())


class SettingsService:
    def __init__(self):
        self.lock = threading.RLock()
        self.state = {'busy': False, 'checking': False, 'message': 'Pulsa Buscar actualizaciones',
                      'log': '', 'checked_at': '', 'reboot_required': False,
                      'sources': [{'kind': k, 'title': TITLES[k], 'detail': '' if self.available(k) else 'No instalado', 'available': self.available(k)} for k in KINDS]}
        self.connection = None
        self._pending_emit = False
        self._last_persist = 0
        self.boot_id = Path('/proc/sys/kernel/random/boot_id').read_text().strip()
        self.state_path = Path(os.environ.get('XDG_STATE_HOME',str(Path.home()/'.local/state')))/'nodalix/updates/last-operation.json'
        self.state.update(phase='idle', reboot_reason='')
        self.state.update(update_state.restore(self.state_path, self.boot_id))
        self.state.update(automatic={}, automatic_busy=False, automatic_error='')
        self._automatic_refreshing = False
        self.wallpapers = WallpaperLibrary()
        self.wallpaper_worker = ThreadPoolExecutor(max_workers=1, thread_name_prefix='wallpaper')
        self.preview_worker = ThreadPoolExecutor(max_workers=1, thread_name_prefix='wallpaper-preview')
        self.optimize_worker = ThreadPoolExecutor(max_workers=1, thread_name_prefix='wallpaper-optimize')
        self.catalog_enrichment = None
        self.wallpaper_optimization = None
        self.wallpaper_monitor = None
        self.catalog_timeout = 0
        # The login screen is shared and needs authentication to change, so the
        # picture that was last published is remembered and never re-sent.
        self.login_state_path = Path(os.environ.get('XDG_STATE_HOME', str(Path.home()/'.local/state')))/'nodalix/login-background.json'
        self.login_signature = None
        self.login_timeout = 0
        self.background_settings = None
        self.login_lock = threading.Lock()

    def monitor_wallpapers(self):
        try:
            self.wallpapers.personal.mkdir(mode=0o700, parents=True, exist_ok=True)
            directory = Gio.File.new_for_path(str(self.wallpapers.personal))
            self.wallpaper_monitor = directory.monitor_directory(Gio.FileMonitorFlags.WATCH_MOVES, None)
            self.wallpaper_monitor.connect('changed', self.wallpaper_file_changed)
        except (OSError, GLib.Error) as error:
            print(f'Wallpaper catalog monitor: {error}', file=sys.stderr)

    def wallpaper_file_changed(self, monitor, file, other_file, event):
        visible = any(item and not item.get_basename().startswith('.') for item in (file, other_file))
        if visible and not self.catalog_timeout:
            self.catalog_timeout = GLib.timeout_add(250, self.notify_wallpaper_files)

    def notify_wallpaper_files(self):
        self.catalog_timeout = 0
        self.catalog_changed()
        return GLib.SOURCE_REMOVE

    def refresh_automatic(self):
        with self.lock:
            if self._automatic_refreshing or self.state['automatic_busy']:return
            self._automatic_refreshing=True
        def refresh():
            try:
                data=automatic_updates.snapshot()
                with self.lock:self.state.update(automatic=data,automatic_error='')
            except (OSError,ValueError,subprocess.SubprocessError) as error:
                with self.lock:self.state['automatic_error']='No se pudo consultar la programación: '+update_state.sanitize(str(error))
            finally:
                with self.lock:self._automatic_refreshing=False
                self.changed()
        threading.Thread(target=refresh,daemon=True).start()

    def set_automatic(self,kind,enabled,invocation):
        if kind not in automatic_updates.KINDS or type(enabled) is not bool:
            raise ValueError('Preferencia de actualización automática inválida')
        with self.lock:
            if self._automatic_refreshing or self.state['automatic_busy'] or self.state['busy'] or self.state['checking']:
                raise ValueError('Espera a que termine la operación actual')
            self.state.update(automatic_busy=True,automatic_error='')
        self.changed()
        def configure():
            error=None
            try:
                helper='/usr/lib/nodalix/automatic-updates-'+('enable' if enabled else 'disable')
                only_legacy=kind=='flatpak' and not enabled and not self.state['automatic'].get('flatpak',{}).get('system_enabled',True)
                if not only_legacy:
                    result=subprocess.run(['/usr/bin/pkexec',helper,kind],capture_output=True,text=True,timeout=180)
                    if result.returncode:
                        raise ValueError(result.stderr.strip() or 'Se canceló la autorización; la preferencia no se ha aplicado.')
                if kind=='flatpak':
                    subprocess.run(['/usr/bin/systemctl','--user','disable','--now','nodalix-update-apps.timer'],
                                   capture_output=True,text=True,timeout=30,check=True)
            except (OSError,ValueError,subprocess.SubprocessError) as failure:
                error=update_state.sanitize(str(failure))[:1500]
            try:
                data=automatic_updates.snapshot()
                with self.lock:self.state['automatic']=data
            except (OSError,ValueError,subprocess.SubprocessError) as failure:
                error=error or 'No se pudo verificar la programación: '+update_state.sanitize(str(failure))
            with self.lock:self.state.update(automatic_busy=False,automatic_error=error or '')
            self.changed()
            def reply():
                if error:invocation.return_dbus_error(INTERFACE+'.Error',error)
                else:invocation.return_value(None)
                return GLib.SOURCE_REMOVE
            GLib.idle_add(reply)
        threading.Thread(target=configure,daemon=True).start()

    def available(self, kind):
        return bool(program({'nodalix':'nodalix-updater', 'system':'pacman', 'apps':'nodalix-apps',
                             'flatpak':'flatpak', 'firmware':'fwupdmgr'}[kind]))

    def changed(self):
        with self.lock:
            if self.connection and not self._pending_emit:
                self._pending_emit = True
                GLib.timeout_add(100, self._emit)

    def _emit(self):
        with self.lock:
            self._pending_emit = False
        self.connection.emit_signal(None, PATH, INTERFACE, 'Changed', None)
        return GLib.SOURCE_REMOVE

    def snapshot(self):
        with self.lock:
            self.state['identity'] = update_state.identity_label()
            recommended=Path('/run/nodalix-updater/reboot-recommended')
            if recommended.exists():
                self.state['reboot_required']=True
                self.state['reboot_boot_id']=self.boot_id
            pending = Path('/run/nodalix-updater/reboot-required').exists()
            self.state['reboot_mandatory'] = pending
            if pending:
                self.state['reboot_required'] = True
                if not self.state['busy']:
                    self.state['message'] = 'Reinicio obligatorio para terminar la migración a GNOME'
            return json.dumps(self.state, ensure_ascii=False)

    def append_log(self, text):
        with self.lock:
            self.state['log'] = (self.state['log'] + update_state.sanitize(text))[-24000:]
            if time.monotonic() - self._last_persist >= 1:
                self.persist()
        self.changed()

    def persist(self):
        with self.lock:
            try: update_state.save(self.state_path, self.state)
            except OSError as error: print('No se pudo guardar el registro: '+str(error), file=sys.stderr)
            self._last_persist = time.monotonic()

    def critical_versions(self):
        try:
            result = subprocess.run(['/usr/bin/pacman','-Q'],capture_output=True,text=True,timeout=15)
            if result.returncode: return None
            critical = {'systemd','glibc','gnome-shell','nodalix-gnome-shell','mutter','linux','linux-lts','linux-zen','linux-hardened'}
            for pkgbase in Path('/usr/lib/modules').glob('*/pkgbase'):
                try: critical.add(pkgbase.read_text().strip())
                except OSError: pass
            return {row.split()[0]:row.split()[1] for row in result.stdout.splitlines()
                    if len(row.split())==2 and row.split()[0] in critical}
        except (OSError,subprocess.SubprocessError): return None

    def start(self, target):
        if target not in KINDS and target != 'all':
            raise ValueError('Tipo de actualización inválido')
        with self.lock:
            if Path('/run/nodalix-updater/reboot-required').exists():
                raise ValueError('Reinicia ahora para terminar la migración a GNOME')
            if self.state['busy'] or self.state['checking'] or self.state['automatic_busy']:
                raise ValueError('Ya hay una operación en curso')
            tasks = [k for k in KINDS if self.available(k)] if target == 'all' else [target]
            # Validate the entire plan before launching or requesting authentication.
            plans = [(k, update_commands(k)) for k in tasks]
            self.state.update(busy=True, log='', phase='installing', message='Preparando actualización')
        self.persist()
        self.changed()
        threading.Thread(target=self._run, args=(plans,), daemon=True).start()

    def _run(self, plans):
        errors = []
        try:
            for kind, commands in plans:
                before = self.critical_versions() if kind=='system' else {}
                with self.lock:
                    self.state['message'] = 'Actualizando '+TITLES[kind]
                self.append_log('\n'+self.state['message']+'\n')
                successful = True
                for command in commands:
                    try:
                        env = {**os.environ, 'PYTHONUNBUFFERED':'1', 'TERM':'dumb'}
                        with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                              text=True, errors='replace', env=env) as process:
                            for line in process.stdout:
                                self.append_log(line)
                            code = process.wait()
                        if code:
                            raise RuntimeError(f'La operación terminó con código {code}')
                    except (OSError, RuntimeError) as error:
                        self.append_log(str(error)+'\n')
                        errors.append(TITLES[kind]+': '+update_state.failure_hint(self.state['log']))
                        successful = False
                        break
                after = self.critical_versions() if kind=='system' else {}
                changed = [name for name in before.keys() | after.keys() if before.get(name)!=after.get(name)] if before is not None and after is not None else []
                if kind=='system' and (before is None or after is None):
                    self.append_log('No se pudo verificar qué paquetes críticos cambiaron. Comprueba si necesitas reiniciar.\n')
                if changed:
                    with self.lock:
                        self.state['reboot_required'] = True
                        self.state['reboot_boot_id'] = self.boot_id
                        self.state['reboot_reason'] = 'Paquetes del sistema cambiados: '+', '.join(sorted(changed))
        finally:
            with self.lock:
                self.state['busy'] = False
                self.state['phase'] = 'failed' if errors else 'reboot-required' if self.state['reboot_required'] else 'completed'
                self.state['message'] = ('No se completó: '+', '.join(errors)) if errors else 'Actualizaciones completadas'
            self.persist()
            self.changed()

    def check(self):
        with self.lock:
            if self.state['busy'] or self.state['checking'] or self.state['automatic_busy']:
                raise ValueError('Ya hay una operación en curso')
            self.state.update(checking=True, phase='checking', message='Buscando actualizaciones')
        self.changed()
        threading.Thread(target=self._check, daemon=True).start()

    def _check(self):
        errors = []
        try:
            for row in self.state['sources']:
                kind = row['kind']
                if not self.available(kind):
                    detail = 'No instalado'
                else:
                    try:
                        if kind == 'nodalix':
                            result = subprocess.run([program('nodalix-updater'),'check','--json'],capture_output=True,text=True,timeout=90)
                            data = json.loads(result.stdout)
                            if result.returncode:
                                raise ValueError(update_state.nodalix_status_label(data))
                            detail = update_state.nodalix_status_label(data)
                        elif kind == 'system':
                            checker = program('checkupdates')
                            result = subprocess.run([checker] if checker else [program('pacman'),'-Qu'],capture_output=True,text=True,timeout=90)
                            if result.returncode not in (0,2):
                                raise ValueError(result.stderr.strip() or 'No se pudieron consultar los repositorios')
                            count = len(result.stdout.splitlines())
                            row['packages'] = update_state.package_updates(result.stdout)
                            detail = f'{count} paquetes disponibles' + ('' if checker else ' (base de datos local)')
                        elif kind == 'flatpak':
                            result = subprocess.run(['/usr/bin/python', '/usr/lib/nodalix-updater/flatpak_updates.py', 'check'],capture_output=True,text=True,timeout=120)
                            data = json.loads(result.stdout)
                            detail = data['detail']
                            if data.get('partial'):
                                errors.append(TITLES[kind])
                        elif kind == 'firmware':
                            result = subprocess.run([program('fwupdmgr'),'get-updates','--json'],capture_output=True,text=True,timeout=45)
                            if result.returncode not in (0,2):raise ValueError('No se pudo consultar el firmware')
                            detail = 'Consulta completada' if result.returncode == 0 else 'Sin actualizaciones disponibles'
                        else:
                            detail = 'Actualiza las aplicaciones gestionadas por Nodalix Apps'
                    except (OSError, ValueError, subprocess.SubprocessError) as error:
                        detail = 'No se pudo comprobar: '+str(error)[:220]
                        errors.append(TITLES[kind])
                        row.pop('packages',None)
                with self.lock:
                    row['detail'] = detail
                self.changed()
            with self.lock:
                self.state['checked_at'] = time.strftime('%H:%M')
                self.state['message'] = ('No se pudo comprobar: '+', '.join(errors) if errors else 'Comprobación terminada')+' · '+self.state['checked_at']
        finally:
            with self.lock:
                self.state['checking'] = False
                self.state['phase'] = 'failed' if errors else 'idle'
            self.persist()
            self.changed()

    def extension(self, method):
        bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        result = bus.call_sync('org.gnome.Shell','/org/gnome/Shell',
                              'org.gnome.Shell.Extensions',method,GLib.Variant('(s)',(HANABI_UUID,)),
                              None,Gio.DBusCallFlags.NONE,2000,None)
        if method == 'EnableExtension' and result and not result.unpack()[0]:
            raise ValueError('El reproductor necesita volver a iniciar sesión para cargarse')

    def wallpaper(self, path):
        path=str(Path(path).resolve())
        items={item['path']:item for item in catalog()}
        if path not in items:
            raise ValueError('El fondo no pertenece a la colección instalada')
        preview=poster_for(Path(path))
        settings=wallpaper_preferences()
        settings.set_string('video-path',path)
        # Native-resolution still for the desktop; thumbnails belong to the gallery.
        if preview.is_file():
            background=Gio.Settings.new('org.gnome.desktop.background')
            background.set_string('picture-uri',preview.as_uri())
            background.set_string('picture-uri-dark',preview.as_uri())
            background.set_enum('picture-options',5)  # zoom
            Gio.Settings.new('org.gnome.desktop.screensaver').set_string('picture-uri',preview.as_uri())
            # Authentication is performed asynchronously so playback never waits for it.
            def synchronize():
                try: self.publish_login(preview)
                except (OSError,RuntimeError,subprocess.TimeoutExpired) as error:
                    print(str(error),file=sys.stderr)
            threading.Thread(target=synchronize,daemon=True).start()
        request_wallpaper(True)
        # The preference is already persisted and GNOME observes its changes.
        # Avoid re-enabling an active renderer or reporting a failed selection
        # when the shell is temporarily busy during first-login startup.
        try:
            info=extension_info()
            if info and info.get('state')!=1:self.extension('EnableExtension')
        except GLib.Error:
            pass
        self.wallpaper_changed()

    def remembered_login(self):
        if self.login_signature is None:
            try:
                value = json.loads(self.login_state_path.read_text(encoding='utf-8')).get('signature', '')
            except (OSError, ValueError, AttributeError):
                value = ''
            self.login_signature = value if isinstance(value, str) else ''
        return self.login_signature

    def remember_login(self, source_signature):
        self.login_signature = source_signature
        try:
            self.login_state_path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
            temporary = self.login_state_path.with_suffix('.tmp')
            temporary.write_text(json.dumps({'signature': source_signature}), encoding='utf-8')
            temporary.replace(self.login_state_path)
        except OSError as error:
            print(f'Login background state: {error}', file=sys.stderr)

    def publish_login(self, image, source=None):
        """Publish one still to the login screen once, whatever its origin."""
        with self.login_lock:
            try:
                identity = signature(Path(source or image).resolve(strict=True))
            except OSError:
                identity = ''
            if identity and identity == self.remembered_login():
                return False
            sync_login(login_image_for(image))
            if identity:
                self.remember_login(identity)
            return True

    def monitor_background(self):
        """Follow the desktop picture so the login screen never keeps a stale one."""
        try:
            self.background_settings = installed_settings('org.gnome.desktop.background')
            if self.background_settings is None:
                return
            for key in ('picture-uri', 'picture-uri-dark', 'picture-options'):
                self.background_settings.connect('changed::' + key, lambda *_: self.schedule_login_sync())
        except GLib.Error as error:
            print(f'Background monitor: {error}', file=sys.stderr)

    def schedule_login_sync(self, delay=1500):
        # Settings writes picture-uri, picture-uri-dark and picture-options one
        # after another; wait for the burst to finish before authenticating.
        if self.login_timeout:
            GLib.source_remove(self.login_timeout)
        self.login_timeout = GLib.timeout_add(delay, self.login_sync_due)

    def login_sync_due(self):
        self.login_timeout = 0
        # Authentication may wait for the user; never block the catalog worker.
        threading.Thread(target=self.sync_static_login, daemon=True).start()
        return GLib.SOURCE_REMOVE

    def current_static_background(self):
        background = installed_settings('org.gnome.desktop.background')
        interface = installed_settings('org.gnome.desktop.interface')
        if background is None or interface is None or background.get_string('picture-options') == 'none':
            return None
        dark = interface.get_string('color-scheme') == 'prefer-dark'
        uri = background.get_string('picture-uri-dark' if dark else 'picture-uri') or background.get_string('picture-uri')
        if not uri.startswith('file://'):
            return None
        path = Gio.File.new_for_uri(uri).get_path()
        return static_image(path) if path else None

    def sync_static_login(self):
        """Copy a static desktop picture to the login screen after leaving a video."""
        try:
            shell = installed_settings('org.gnome.shell')
            if shell is None or HANABI_UUID in shell.get_strv('enabled-extensions'):
                return  # the animated flow publishes its own still
            source = self.current_static_background()
            if source is not None:
                self.publish_login(source)
        except (OSError, ValueError, RuntimeError, GLib.Error, subprocess.SubprocessError) as error:
            print(f'Login background: {error}', file=sys.stderr)

    def reset_screensaver_still(self):
        """Forget the animated wallpaper's poster on the lock screen."""
        try:
            screensaver = installed_settings('org.gnome.desktop.screensaver')
            if screensaver is None or 'picture-uri' not in screensaver.props.settings_schema.list_keys():
                return
            current = screensaver.get_string('picture-uri')
            posters = ((xdg_directory('XDG_CACHE_HOME', '.cache') / 'nodalix').as_uri() + '/',
                       'file:///usr/share/nodalix/wallpaper-stills/')
            if current.startswith(posters):
                screensaver.reset('picture-uri')
        except GLib.Error as error:
            print(f'Screensaver wallpaper: {error}', file=sys.stderr)

    def wallpaper_changed(self):
        if self.connection:
            self.connection.emit_signal(None, PATH, INTERFACE, 'WallpaperChanged', None)

    def stop_wallpaper(self):
        request_wallpaper(False)
        self.reset_screensaver_still()
        try:
            self.extension('DisableExtension')
        finally:
            self.wallpaper_changed()
            # The static picture is chosen right after this call; publish it.
            GLib.idle_add(self.schedule_login_sync)

    def catalog_changed(self):
        if self.connection:
            self.connection.emit_signal(None, PATH, INTERFACE, 'WallpaperCatalogChanged', None)
        return GLib.SOURCE_REMOVE

    def enrich_wallpaper_catalog(self):
        if self.catalog_enrichment and not self.catalog_enrichment.done():
            return
        self.catalog_enrichment = self.preview_worker.submit(self.wallpapers.enrich)

        def complete(future):
            try:
                if future.result():
                    self.catalog_changed()
            except (OSError, ValueError) as error:
                print(f'Wallpaper catalog: {error}', file=sys.stderr)
            return GLib.SOURCE_REMOVE

        self.catalog_enrichment.add_done_callback(lambda future: GLib.idle_add(complete, future))

    def wallpaper_operation(self, method, parameters):
        if method == 'SetWallpaper':
            self.wallpaper(*parameters)
        elif method == 'StopWallpaper':
            self.stop_wallpaper()
        elif method == 'SetWallpaperOption':
            key, value = parameters
            if key not in WALLPAPER_OPTIONS or value not in WALLPAPER_OPTIONS[key]:
                raise ValueError('Opción de fondos animados inválida')
            settings = wallpaper_preferences()
            if not settings.props.settings_schema.has_key(key):
                raise ValueError('El reproductor no admite esta opción')
            if key == 'pause-on-maximize-or-fullscreen':
                settings.set_int(key, value)
            else:
                settings.set_boolean(key, bool(value))
            self.wallpaper_changed()
        else:
            return self.wallpaper_library_operation(method, parameters)
        return None

    def wallpaper_library_operation(self, method, parameters):
        if method == 'FindWallpaperDuplicates':
            selected = wallpaper_preferences().get_string('video-path')
            return GLib.Variant('(as)', (self.wallpapers.duplicates(selected),))
        if method == 'ImportWallpapers':
            result = self.wallpapers.import_videos(*parameters)
            GLib.idle_add(self.catalog_changed)
            return GLib.Variant('(s)', (json.dumps(result, ensure_ascii=False),))
        if method == 'OptimizeWallpaper':
            self.wallpapers.optimize(*parameters)
        elif method == 'DeleteWallpapers':
            paths, duplicates_only = parameters
            selected = wallpaper_preferences().get_string('video-path')
            self.wallpapers.delete(paths, selected, duplicates_only)
        elif method == 'FavoriteWallpaper':
            self.wallpapers.favorite(*parameters)
        GLib.idle_add(self.catalog_changed)
        return None

    def dispatch_wallpaper_operation(self, method, parameters, invocation):
        arguments = parameters.unpack()
        optimizing = method == 'OptimizeWallpaper'
        if optimizing:
            if self.wallpaper_optimization:
                raise ValueError('Ya se está preparando una copia a 60 FPS')
            self.wallpaper_optimization = threading.Event()
            arguments = (*arguments, self.wallpaper_optimization)
        worker = self.optimize_worker if optimizing else self.wallpaper_worker
        future = worker.submit(self.wallpaper_operation, method, arguments)

        def complete(result):
            if optimizing:
                self.wallpaper_optimization = None
            try:
                invocation.return_value(result.result())
            except (GLib.Error, OSError, ValueError, subprocess.SubprocessError) as error:
                message = ('No se pudo procesar el vídeo' if isinstance(error, subprocess.SubprocessError)
                           else str(error))
                invocation.return_dbus_error(INTERFACE + '.Error', message)
            return GLib.SOURCE_REMOVE

        future.add_done_callback(lambda result: GLib.idle_add(complete, result))

    def method_call(self, connection, sender, object_path, interface, method, parameters, invocation):
        try:
            if method == 'GetUpdates':
                invocation.return_value(GLib.Variant('(s)',(self.snapshot(),)))
                return
            if method == 'SetAutomaticUpdate':
                self.set_automatic(*parameters.unpack(),invocation)
                return
            if method == 'RefreshAutomaticUpdates':
                self.refresh_automatic()
                invocation.return_value(None)
                return
            if method == 'GetWallpapers':
                invocation.return_value(GLib.Variant('(s)',(json.dumps(catalog(),ensure_ascii=False),)))
                self.enrich_wallpaper_catalog()
                return
            if method == 'GetWallpaperState':
                invocation.return_value(GLib.Variant('(s)',(wallpaper_snapshot(),)))
                return
            if method == 'GetLocalSend':
                invocation.return_value(GLib.Variant('(s)',(localsend_snapshot(),)))
                return
            if method == 'SetLocalSendOption':
                set_localsend_option(*parameters.unpack())
            elif method == 'SetLocalSendFavorite':
                set_localsend_favorite(*parameters.unpack())
            elif method == 'SetLocalSendEnabled':
                desired=parameters.unpack()[0]
                result=localsend_call('SetEnabled',GLib.Variant('(b)',(desired,)))
                if bool(result.unpack()[0])!=desired: raise ValueError('No se pudo activar LocalSend; revisa su certificado')
            elif method == 'RefreshLocalSend':
                localsend_call('Refresh')
            elif method == 'CheckUpdates':
                self.check()
            elif method == 'Restart':
                with self.lock:
                    if self.state['busy'] or self.state['checking'] or self.state['automatic_busy']:
                        raise ValueError('Espera a que termine la actualización')
                bus = Gio.bus_get_sync(Gio.BusType.SYSTEM, None)
                bus.call_sync('org.freedesktop.login1', '/org/freedesktop/login1',
                              'org.freedesktop.login1.Manager', 'Reboot',
                              GLib.Variant('(b)', (True,)), None,
                              Gio.DBusCallFlags.NONE, -1, None)
            elif method == 'StartUpdate':
                self.start(parameters.unpack()[0])
            elif method == 'CancelWallpaperOptimization':
                if self.wallpaper_optimization:
                    self.wallpaper_optimization.set()
            elif method in {'SetWallpaper', 'StopWallpaper', 'OptimizeWallpaper', 'ImportWallpapers',
                            'FindWallpaperDuplicates', 'DeleteWallpapers', 'FavoriteWallpaper',
                            'SetWallpaperOption'}:
                self.dispatch_wallpaper_operation(method, parameters, invocation)
                return
            else:
                raise ValueError('Operación no admitida')
            invocation.return_value(None)
        except (ValueError, GLib.Error) as error:
            invocation.return_dbus_error(INTERFACE+'.Error',str(error))


def main():
    service = SettingsService()
    loop = GLib.MainLoop()
    def acquired(connection, name):
        service.connection = connection
        node = Gio.DBusNodeInfo.new_for_xml(XML)
        connection.register_object(PATH,node.interfaces[0],service.method_call,None,None)
        service.monitor_wallpapers()
        service.monitor_background()
        service.refresh_automatic()
    Gio.bus_own_name(Gio.BusType.SESSION,BUS,Gio.BusNameOwnerFlags.NONE,acquired,None,
                     lambda connection,name:loop.quit())
    loop.run()


if __name__ == '__main__':
    main()
