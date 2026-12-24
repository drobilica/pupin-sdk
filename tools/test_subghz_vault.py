import tempfile
import unittest
from pathlib import Path
from subghz_vault import Vault, InvalidTag, merge, unpack, read_folder, report


class Archive(unittest.TestCase):
    def test_archive(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            db = root / "test.db"
            files = {"SUMMARY.txt": b"Verified 2 signals and 1 remote maps. Missing button references: 0.\n",
                     "subghz/first.sub": b"Protocol: RAW\n# Possible family: Ditec GOL4\nRAW_Data: 400 -800\n",
                     "subghz/second.sub": b"Protocol: RAW\n# Possible family: Ditec GOL4\nRAW_Data: 400 -800\n",
                     "subghz_remote/room.txt": b"PUPIN_7: /ext/subghz/second.sub\nLABEL_7: <script>\n"}
            v = Vault(db, b"test passphrase")
            first, added = v.save(files)
            self.assertEqual(added, 3)
            self.assertEqual(v.save(files), (first, 0))
            new = merge(files)
            self.assertIn(b"/first.sub", new["subghz_remote/room.txt"])
            self.assertEqual(len(merge(dict(files, **{"metadata/second.txt": b"note"}))), 5)
            second, added = v.save(new)
            self.assertEqual(added, 2)
            self.assertEqual(v.load(first), files)
            self.assertEqual(v.load(second), new)
            self.assertNotIn(b"first.sub", db.read_bytes())
            unpack(v.load(first), root / "copy")
            self.assertEqual(read_folder(root / "copy"), files)
            report(files, root / "report")
            page = (root / "report").read_text()
            self.assertIn("possible Ditec GOL4", page)
            self.assertIn("<svg", page)
            self.assertNotIn("<script>", page)
            with self.assertRaises(ValueError):
                unpack(dict(files, **{"subghz/../../bad.sub": b"x"}), root / "bad")
            with self.assertRaises(InvalidTag):
                Vault(db, b"wrong")
            with v.db:
                v.db.execute("UPDATE objects SET data = zeroblob(64)")
            with self.assertRaises(InvalidTag):
                v.load(second)
            v.db.close()


if __name__ == "__main__":
    unittest.main()
