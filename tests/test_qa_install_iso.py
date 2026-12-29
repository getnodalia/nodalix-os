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

    def test_typing_releases_each_character_and_its_modifiers_in_one_qmp_batch(self):
        from unittest.mock import patch, Mock
        vm = Mock()
        with patch('time.sleep'):
            QA['VM'].type_text(vm, 'A4')
        self.assertEqual(vm.qmp.call_count, 2)
        for call, codes in zip(vm.qmp.call_args_list, [['shift', 'a', 'a', 'shift'], ['4', '4']], strict=True):
            self.assertEqual(call.args[0], 'input-send-event')
            data = [e['data'] for e in call.kwargs['events']]
            self.assertEqual([d['key']['data'] for d in data], codes)
            self.assertEqual([d['down'] for d in data], [True]*(len(codes)//2)+[False]*(len(codes)//2))
