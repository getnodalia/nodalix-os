"""Native folders follow launcher precedence, new suite apps and user folders."""
import importlib.util
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SOURCE=Path(__file__).resolve().parents[1]/'integrations/scripts/nodalix-organize-apps.py'
spec=importlib.util.spec_from_file_location('organizer',SOURCE)
organizer=importlib.util.module_from_spec(spec);spec.loader.exec_module(organizer)


class AppOrganization(unittest.TestCase):
    def test_future_suite_apps_and_standard_categories(self):
        for app in ('dev.danielmiguelt.FutureTool.desktop','dev.danielmiguelt.Forja.desktop'):
            self.assertTrue(organizer.is_nodalia(app,{'Categories':'Graphics;'}))
        self.assertTrue(organizer.is_nodalia('new.desktop',{'X-Nodalia-App':'true'}))
        self.assertFalse(organizer.is_nodalia('minecraft.desktop',{'Categories':'Game;'}))
        self.assertEqual(organizer.classify('minecraft.desktop',{'Categories':'Game;'}),'games')
        self.assertEqual(organizer.classify('editor.desktop',{'Categories':'Utility;TextEditor;'}),'utilities')
        self.assertEqual(organizer.classify('browser.desktop',{'Categories':'Network;WebBrowser;'}),'internet')
        self.assertEqual(organizer.classify('freecad.desktop',{'Categories':'Graphics;'}),'engineering')

    def test_real_gio_folder_updates_are_idempotent_and_preserve_custom_folders(self):
        code=r'''
import json,runpy
from pathlib import Path
from gi.repository import Gio
m=runpy.run_path(SOURCE)
home=Path.home();low=home/'system';high=home/'user'
low.mkdir();high.mkdir()
def entry(folder,name,categories='Utility;',extra=''):
    path=folder/name;path.parent.mkdir(parents=True,exist_ok=True)
    path.write_text('[Desktop Entry]\nType=Application\nName='+name+'\nExec=/usr/bin/true\nCategories='+categories+'\n'+extra)
entry(low,'dev.danielmiguelt.Future.desktop','Graphics;')
entry(high,'dev.danielmiguelt.Torno.desktop','Graphics;Engineering;')
entry(high,'dev.danielmiguelt.Forja.desktop','Graphics;Engineering;')
entry(high,'dev.danielmiguelt.Letra.desktop','Office;WordProcessor;')
entry(high,'dev.danielmiguelt.Lamina.desktop','Office;Presentation;')
entry(high,'dev.danielmiguelt.Trama.desktop','Graphics;VectorGraphics;')
entry(high,'dev.danielmiguelt.Vinilo.desktop','AudioVideo;Audio;Player;')
entry(high,'dev.danielmiguelt.Codigo.desktop','Development;Debugger;')
entry(low,'hidden.desktop');entry(high,'hidden.desktop',extra='Hidden=true\n')
entry(low,'editor.desktop','Utility;TextEditor;')
entry(low,'personal.desktop','Graphics;')
entry(low,'kde.desktop',extra='OnlyShowIn=KDE;\n')
entry(low,'missing.desktop',extra='TryExec=/nonexistent/nodalix-test\n')
entry(low,'nested/tool.desktop','Network;')
settings=Gio.Settings.new('org.gnome.desktop.app-folders')
settings.set_strv('folder-children',['my-folder','nodalix-craft'])  # a folder earlier releases made
custom=Gio.Settings.new_with_path('org.gnome.desktop.app-folders.folder','/org/gnome/desktop/app-folders/folders/my-folder/')
custom.set_string('name','Mi carpeta');custom.set_strv('apps',['personal.desktop','dev.danielmiguelt.Future.desktop'])
custom.set_strv('categories',['Graphics'])
suite=Gio.Settings.new_with_path('org.gnome.desktop.app-folders.folder','/org/gnome/desktop/app-folders/folders/nodalia/')
suite.set_strv('excluded-apps',['dev.danielmiguelt.Future.desktop'])
groups=m['organize'](home,[low,high])
suite_apps=['dev.danielmiguelt.'+name+'.desktop' for name in ('Codigo','Forja','Future','Lamina','Letra','Torno','Trama','Vinilo')]
assert groups['nodalia']==sorted(suite_apps),groups
assert 'nodalix-craft' not in settings.get_strv('folder-children'),settings.get_strv('folder-children')
assert groups['engineering']==['dev.danielmiguelt.Forja.desktop','dev.danielmiguelt.Torno.desktop'],groups
assert groups['office']==['dev.danielmiguelt.Lamina.desktop','dev.danielmiguelt.Letra.desktop'],groups
assert groups['development']==['dev.danielmiguelt.Codigo.desktop'],groups
assert all('dev.danielmiguelt.'+n+'.desktop' in groups['multimedia'] for n in ('Trama','Vinilo','Future')),groups
assert groups['internet']==['nested-tool.desktop'],groups
assert groups['utilities']==['editor.desktop'],groups
assert custom.get_string('name')=='Mi carpeta'
assert custom.get_strv('apps')==['personal.desktop','dev.danielmiguelt.Future.desktop']
assert custom.get_strv('excluded-apps')==[]
assert suite.get_strv('excluded-apps')==[]
first=settings.get_strv('folder-children');assert 'my-folder' in first
assert m['organize'](home,[low,high])==groups
assert settings.get_strv('folder-children')==first
entry(high,'dev.danielmiguelt.BrandNew.desktop','Development;')
assert 'dev.danielmiguelt.BrandNew.desktop' in m['organize'](home,[low,high])['nodalia']
backup=home/'.local/state/nodalix/app-folders/before-040-multiple-folders.json'
assert backup.stat().st_mode & 0o777==0o600
assert json.loads(backup.read_text())['children']==['my-folder','nodalix-craft']
'''
        with tempfile.TemporaryDirectory() as directory:
            env=dict(os.environ,HOME=directory,XDG_STATE_HOME=directory+'/.local/state',
                     GSETTINGS_BACKEND='memory',XDG_CURRENT_DESKTOP='GNOME')
            result=subprocess.run([sys.executable,'-c','SOURCE='+repr(str(SOURCE))+'\n'+code],
                                  env=env,capture_output=True,text=True)
            self.assertEqual(result.returncode,0,result.stdout+result.stderr)

    def test_gnome_stock_folders_are_retired_unless_renamed(self):
        # GNOME's own "Utilities" and "System" folders sat beside Nodalix's,
        # so the live ISO showed two "Utilidades" in the app grid.
        code=r'''
import runpy
from pathlib import Path
from gi.repository import Gio
m=runpy.run_path(SOURCE)
home=Path.home();apps=home/'apps';apps.mkdir()
for name,categories in (('editor.desktop','Utility;TextEditor;'),('monitor.desktop','System;Monitor;')):
    (apps/name).write_text('[Desktop Entry]\nType=Application\nName='+name+'\nExec=/usr/bin/true\nCategories='+categories+'\n')
def folder(name):
    return Gio.Settings.new_with_path('org.gnome.desktop.app-folders.folder','/org/gnome/desktop/app-folders/folders/'+name+'/')
settings=Gio.Settings.new('org.gnome.desktop.app-folders')
settings.set_strv('folder-children',['System','Utilities','YaST','Pardus'])
folder('System').set_string('name','X-GNOME-Shell-System.directory')
folder('System').set_strv('apps',['monitor.desktop'])
folder('Utilities').set_string('name','Mis utilidades')
folder('Utilities').set_strv('apps',['editor.desktop'])
folder('YaST').set_string('name','suse-yast.directory')
folder('Pardus').set_string('name','X-Pardus-Apps.directory')
groups=m['organize'](home,[apps])
children=settings.get_strv('folder-children')
assert 'System' not in children and 'YaST' not in children and 'Pardus' not in children,children
assert 'Utilities' in children,children
assert groups['administration']==['monitor.desktop'],groups
assert 'utilities' not in groups,groups
'''
        with tempfile.TemporaryDirectory() as directory:
            env=dict(os.environ,HOME=directory,XDG_STATE_HOME=directory+'/.local/state',
                     GSETTINGS_BACKEND='memory',XDG_CURRENT_DESKTOP='GNOME')
            result=subprocess.run([sys.executable,'-c','SOURCE='+repr(str(SOURCE))+'\n'+code],
                                  env=env,capture_output=True,text=True)
            self.assertEqual(result.returncode,0,result.stdout+result.stderr)
