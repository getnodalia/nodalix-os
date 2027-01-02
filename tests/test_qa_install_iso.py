"""Contract of the disposable host-side installation test."""
import hashlib
from pathlib import Path
import runpy
import tempfile
import unittest

QA = runpy.run_path(str(Path(__file__).resolve().parents[1]/'tools/qa_install_iso.py'))


class RoundtripTests(unittest.TestCase):
    def test_only_a_new_disk_is_used_and_only_the_first_boot_has_a_cdrom(self):
        with tempfile.TemporaryDirectory() as name:
            path = Path(name)
            image = path/'nodalix.iso'
            image.write_bytes(b'iso')
            with self.assertRaises((ValueError, FileNotFoundError)):
                QA['machine'](path, None)
            first = QA['machine'](path, image)
            second = QA['machine'](path, None)
            self.assertIn(str(image), first)
            self.assertIn('-cdrom', first)
            self.assertNotIn('-cdrom', second)
            self.assertNotIn(str(image), second)
            for cmd in (first, second):
                self.assertIn('file=system.raw,format=raw,if=virtio', cmd)
                self.assertNotIn('-kernel', cmd)
                self.assertNotIn('-snapshot', cmd)
            with self.assertRaises(FileExistsError):
                QA['machine'](path, image)
            disk = path/'system.raw'
            disk.unlink()
            disk.symlink_to(image)
            with self.assertRaises(ValueError):
                QA['machine'](path, None)
            self.assertEqual(image.read_bytes(), b'iso')

    def test_checksum_is_required_before_any_vm_launch(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            image = root/'nodalix.iso'
            image.write_bytes(b'example')
            digest = hashlib.sha256(image.read_bytes()).hexdigest()
            sums = root/'SHA256SUMS'
            line = f'{digest}  dist/iso-output/nodalix.iso\n'
            sums.write_text(line)
            self.assertEqual(QA['verify_iso'](image), digest)
            for invalid in [line*2, line.replace('nodalix', 'other'), '', line.replace(digest, '0'*64)]:
                sums.write_text(invalid)
                with self.assertRaises(ValueError):
                    QA['verify_iso'](image)

    def test_never_guess_the_destination_or_review(self):
        eligible = [('elegir', 1181, 316), ('640', 1222, 315)]
        self.assertEqual(QA['destination'](eligible), (1181, 316))
        for rows in [[], eligible[:1], eligible*2, [eligible[0], ('640', 1222, 500)]]:
            self.assertIsNone(QA['destination'](rows))
        labels = 'confirma particiones devvda escribe borrar'.split()
        rows = [(label, 400, 200) for label in labels]
        self.assertTrue(QA['review'](rows))
        for i in range(len(rows)):
            self.assertFalse(QA['review'](rows[:i]+rows[i+1:]))

    def test_restart_requires_the_verified_summary_for_the_exact_user_and_disk(self):
        rows = [(name, 586, 410) for name in 'nodalix listo verificada devvda marina retira'.split()]
        self.assertEqual(QA['restart_position'](rows), (611, 452))
        self.assertEqual(QA['restart_position'](rows + [('reiniciar', 620, 449)]), (620, 449))
        for index in range(len(rows)):
            with self.assertRaises(ValueError):
                QA['restart_position'](rows[:index] + rows[index+1:])
        with self.assertRaises(ValueError):
            QA['restart_position'](rows + [('reiniciar', 1220, 826)])
        with self.assertRaises(RuntimeError):
            QA['completed']([(word, 600, 400) for word in 'revisa discos detectados'.split()])

    def test_fast_guest_reset_never_requests_another_frame_after_release(self):
        from unittest.mock import Mock, call, patch
        vm = QA['VM'].__new__(QA['VM'])
        vm.size = (1440, 900)
        vm.proc = Mock()
        vm.proc.wait.return_value = 0
        vm.qmp = Mock()
        vm.record = Mock(side_effect=[None, BrokenPipeError('QMP closed on reset')])
        ready = [(name, 586, 410) for name in 'nodalix listo verificada devvda marina retira'.split()]
        with patch('time.sleep'):
            QA['restart'](vm, ready)
        vm.record.assert_called_once_with(1.2)
        vm.proc.wait.assert_called_once_with(timeout=180)
        self.assertEqual(vm.qmp.call_args_list[1:], [
            call('input-send-event', events=[dict(type='btn', data=dict(button='left', down=down))])
            for down in (True, False)])
        vm.record = Mock()
        with patch('time.sleep'):
            vm.click(611, 452)
        self.assertEqual(vm.record.call_args_list, [call(1.2), call(2)])

    def test_restart_requires_acknowledged_input_and_normal_guest_exit(self):
        from subprocess import TimeoutExpired
        from unittest.mock import Mock
        vm = Mock()
        ready = [(name, 586, 410) for name in 'nodalix listo verificada devvda marina retira'.split()]
        with self.assertRaises(ValueError):
            QA['restart'](vm, ready[:-1])
        vm.send_click.assert_not_called()
        vm.send_click.side_effect = BrokenPipeError()
        with self.assertRaises(BrokenPipeError):
            QA['restart'](vm, ready)
        vm.proc.wait.assert_not_called()
        vm.send_click.side_effect = None
        vm.proc.wait.return_value = 1
        with self.assertRaisesRegex(RuntimeError, 'did not exit normally'):
            QA['restart'](vm, ready)
        vm.proc.wait.side_effect = TimeoutExpired('qemu', 180)
        with self.assertRaises(TimeoutExpired):
            QA['restart'](vm, ready)

    def test_summary_retries_the_same_frame_and_maps_the_verified_button_back(self):
        from unittest.mock import patch
        reader = QA['summary_words']
        # The 1440x900 recording gave "Idevivda" instead of "/dev/vda".
        original = [(word, 600, 370) for word in 'nodalix listo verificada idevivda marina retira'.split()]
        self.assertFalse(QA['completed'](original))
        enlarged = [(word, 100, 740) for word in 'nodalix listo verificada devvda marina retira'.split()]
        enlarged.append(('reiniciar', 100, 824))
        with patch.dict(reader.__globals__, words=lambda frame: original if frame == b'raw' else enlarged):
            with patch('subprocess.run') as scale:
                scale.return_value.stdout = b'zoom'
                rows = reader(b'raw')
                self.assertEqual(scale.call_args.kwargs['input'], b'raw')
                self.assertEqual(QA['restart_position'](rows), (610, 412))

    def test_summary_never_combines_partial_reads_or_guesses_a_device(self):
        from unittest.mock import patch
        reader = QA['summary_words']
        def labels(names):
            return [(word, 600, 370) for word in names.split()]
        original = labels('nodalix listo verificada idevivda marina retira')
        for partial in ('nodalix listo verificada devvdb marina retira',
                        'nodalix listo verificada devvda mario retira',
                        'nodalix listo devvda marina retira'):
            with self.subTest(partial=partial), patch('subprocess.run') as scale:
                scale.return_value.stdout = b'zoom'
                with patch.dict(reader.__globals__, words=lambda frame: (
                        original if frame == b'raw' else labels(partial))):
                    with self.assertRaises(ValueError):
                        QA['restart_position'](reader(b'raw'))
        with patch.dict(reader.__globals__, words=lambda _: labels('revisa discos detectados')):
            with self.assertRaises(RuntimeError):
                reader(b'error')

    def test_gdm_contrast_pass_locates_the_exact_account_in_guest_coordinates(self):
        from unittest.mock import patch
        reader = QA['first_boot_words']
        account = QA['has'](QA['ACCOUNT'])
        with patch.dict(reader.__globals__, words=lambda frame: (
                [('lista', 726, 459)] if frame == b'raw' else [('marina', 1334, 796)])):
            with patch('subprocess.run') as scale:
                scale.return_value.stdout = b'contrast'
                rows = reader(b'raw', account)
                self.assertEqual(scale.call_args.kwargs['input'], b'raw')
                self.assertEqual(QA['find'](rows, QA['ACCOUNT']), (667, 398))
                scale.assert_called_once()
        with patch.dict(reader.__globals__, words=lambda _: [('marina', 667, 398)]):
            with patch('subprocess.run') as scale:
                self.assertEqual(reader(b'raw', account), [('marina', 667, 398)])
                scale.assert_not_called()

    def test_first_boot_does_not_infer_login_or_combine_partial_terminal_reads(self):
        from unittest.mock import patch
        reader = QA['first_boot_words']
        for target, raw, zoom in [
            (('marina',), 'lista', 'mariina'),
            (('contrasena',), 'marina', 'contrasenas'),
            (('marina', 'vda'), 'marina', 'vda'),
        ]:
            with self.subTest(target=target), patch('subprocess.run') as scale:
                scale.return_value.stdout = b'zoom'
                with patch.dict(reader.__globals__, words=lambda frame: [
                        (raw if frame == b'raw' else zoom, 800, 600)]):
                    check = QA['has'](*target)
                    self.assertFalse(check(reader(b'raw', check)))

    def test_desktop_requires_search_in_the_top_left_panel(self):
        ready = QA['desktop_panel']
        self.assertFalse(ready([]))
        self.assertFalse(ready([('marina', 667, 398), ('buscar', 700, 16),
                                ('buscar', 45, 80), ('buscando', 46, 16)]))
        self.assertTrue(ready([('buscar', 46, 16)]))

    def test_first_boot_does_not_send_shortcut_to_a_slow_greeter(self):
        from unittest.mock import Mock, call, patch
        login = [('nodalix', 667, 398), ('usuario', 700, 420)]
        password = [('contrasena', 656, 478)]
        for visible in (False, True):
            with self.subTest(visible=visible), patch('time.sleep'):
                vm = Mock()
                vm.wait.side_effect = [login, password,
                                       [('buscar', 46, 16)] if visible else TimeoutError('panel'),
                                       TimeoutError('prompt')]
                with self.assertRaisesRegex(TimeoutError, 'prompt' if visible else 'panel'):
                    QA['first_boot'](vm, 'disposable')
                self.assertIs(vm.wait.call_args_list[2].args[1], QA['desktop_panel'])
                self.assertTrue(vm.wait.call_args_list[0].args[1](login))
                self.assertFalse(vm.wait.call_args_list[0].args[1]([('marina', 667, 398)]))
                keys = [call('ret'), call('ret')]
                if visible:
                    keys.append(call('meta_l', 'ret'))
                self.assertEqual(vm.key.call_args_list, keys)
                self.assertEqual(vm.type_text.call_args_list, [call('marina'), call('disposable')])

    def test_terminal_requires_a_shell_prompt_not_the_panel_or_tab_title(self):
        prompt = QA['terminal_prompt']
        titles = [('marinanodalix', 227, 16), ('marinanodalix', 390, 212)]
        self.assertIsNone(prompt(titles))
        self.assertIsNone(prompt(titles + [('anothernodalix', 352, 255)]))
        self.assertEqual(prompt(titles + [('marinanodalix', 352, 255)]), (352, 255))

    def test_no_terminal_input_until_prompt_and_focus_then_require_actual_output(self):
        from unittest.mock import Mock, call
        vm = Mock()
        vm.wait.side_effect = [TimeoutError('prompt')]
        with self.assertRaises(TimeoutError):
            QA['probe_terminal'](vm)
        vm.type_text.assert_not_called()
        vm.click.assert_not_called()
        vm.reset_mock()
        vm.wait.side_effect = [[('marinanodalix', 352, 255)], TimeoutError('missing user')]
        with self.assertRaisesRegex(TimeoutError, 'missing user'):
            QA['probe_terminal'](vm)
        self.assertEqual(vm.type_text.call_args_list, [call('whoami', interval=.6)])
        user_check = vm.wait.call_args.args[1]
        self.assertFalse(user_check([('marina', 667, 16), ('marinanodalix', 352, 255)]))
        self.assertTrue(user_check([('marina', 360, 280)]))
        vm.reset_mock()
        vm.wait.side_effect = [[('marinanodalix', 352, 255)],
                               [('marina', 360, 280)], TimeoutError('missing disk')]
        with self.assertRaises(TimeoutError):
            QA['probe_terminal'](vm)
        self.assertEqual(vm.method_calls[1:4], [
            call.click(950, 255), call.type_text('whoami', interval=.6), call.key('ret')])
        self.assertEqual(vm.method_calls[4].args[0], 'installed user')
        self.assertEqual(vm.method_calls[5:7], [call.type_text('lsblk', interval=.6), call.key('ret')])
        check = vm.wait.call_args.args[1]
        self.assertFalse(check([('marina', 360, 280), ('vdb', 302, 336)]))
        self.assertFalse(check([('marinanodalix', 352, 255), ('vda', 302, 336)]))
        self.assertFalse(check([('marina', 360, 280), ('vda', 302, 16)]))
        self.assertTrue(check([('marina', 360, 280), ('vda', 302, 336)]))

    def test_layout_independent_probe_fails_closed_without_session_output(self):
        from unittest.mock import Mock, call
        vm = Mock()
        vm.wait.side_effect = [[('marinanodalix', 352, 255)],
                               [('marina', 360, 280)],
                               [('marina', 360, 280), ('vda', 302, 336)],
                               [('greetd', 370, 381)],
                               TimeoutError('no session')]
        with self.assertRaisesRegex(TimeoutError, 'no session'):
            QA['probe_terminal'](vm)
        self.assertEqual(vm.type_text.call_args_list, [
            call('whoami', interval=.6), call('lsblk', interval=.6),
            call('loginctl show-session auto -p Service --value', interval=.6),
            call('pgrep -a compos', interval=.6)])
        self.assertEqual(vm.key.call_args_list, [call('ret')] * 4)
        service = vm.wait.call_args_list[-2].args[1]
        self.assertFalse(service([('gdm-password', 370, 381), ('greetd', 400, 16)]))
        self.assertTrue(service([('greetd', 370, 381)]))
        self.assertIs(vm.wait.call_args.args[1], QA['native_session'])

    def test_native_session_needs_process_output_not_the_echoed_command(self):
        command = [('ps', 300, 360), ('c', 340, 360), ('nodalixcompositor', 460, 360),
                   ('o', 560, 360), ('args', 600, 360)]
        self.assertFalse(QA['native_session'](command))
        self.assertFalse(QA['native_session'](command + [('session', 640, 16)]))
        self.assertFalse(QA['native_session'](command + [('session', 640, 390)]))
        self.assertTrue(QA['native_session'](command + [
            ('usrlibnodalixshellnodalixcompositor', 500, 390), ('session', 680, 392)]))
        binary = 'usrlibnodalixshellnodalixcompositor'
        self.assertTrue(QA['native_session']([(binary + 'session', 500, 390)]))
        for word in ('nodalixcompositor', 'tmpnodalixcompositor', 'pgrepacompos'):
            self.assertFalse(QA['native_session']([(word + 'session', 500, 390)]))
            self.assertFalse(QA['native_session']([(word, 500, 390), ('session', 680, 390)]))
        for x, y in ((680, 16), (680, 410), (400, 390)):
            self.assertFalse(QA['native_session']([(binary, 500, 390), ('session', x, y)]))

    def test_terminal_ocr_retries_sparse_contrast_on_the_same_frame(self):
        from unittest.mock import patch
        reader = QA['terminal_words']
        frame = b'P6\n1440 900\n255\n'
        original = [('marina', 240, 120)]
        complete = [('marina', 240, 120), ('vda', 120, 288)]
        with patch('subprocess.run') as scale:
            scale.side_effect = [type('Result', (), {'stdout': b'block'})(),
                                 type('Result', (), {'stdout': b'sparse'})()]
            with patch.dict(reader.__globals__, words=lambda data, **kwargs: (
                    original if data == b'block' else complete)):
                rows = reader(frame, QA['installed_user_and_disk'])
            self.assertEqual(rows, [('marina', 360, 280), ('vda', 320, 336)])
            for attempt in scale.call_args_list:
                self.assertEqual(attempt.kwargs['input'], frame)
            self.assertIn('format=gray,negate', scale.call_args.args[0][scale.call_args.args[0].index('-vf')+1])

    def test_terminal_ocr_never_mixes_partial_contrast_reads(self):
        from unittest.mock import patch
        reader = QA['terminal_words']
        frame = b'P6\n1440 900\n255\n'
        with patch('subprocess.run') as scale:
            scale.side_effect = [type('Result', (), {'stdout': b'block'})(),
                                 type('Result', (), {'stdout': b'sparse'})()]
            with patch.dict(reader.__globals__, words=lambda data, **kwargs: (
                    [('marina', 240, 120)] if data == b'block' else [('vda', 120, 288)]),
                    first_boot_words=lambda *_: []):
                self.assertFalse(QA['installed_user_and_disk'](
                    reader(frame, QA['installed_user_and_disk'])))

    def test_typing_releases_each_character_and_its_modifiers_in_one_qmp_batch(self):
        from unittest.mock import patch, Mock
        vm = Mock()
        with patch('time.sleep'):
            QA['VM'].type_text(vm, 'A -4')
        self.assertEqual(vm.qmp.call_count, 4)
        expected = [['shift', 'a', 'a', 'shift'], ['spc', 'spc'],
                    ['kp_subtract', 'kp_subtract'], ['4', '4']]
        for call, codes in zip(vm.qmp.call_args_list, expected, strict=True):
            self.assertEqual(call.args[0], 'input-send-event')
            data = [e['data'] for e in call.kwargs['events']]
            self.assertEqual([d['key']['data'] for d in data], codes)
            self.assertEqual([d['down'] for d in data], [True]*(len(codes)//2)+[False]*(len(codes)//2))
