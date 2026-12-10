import contextlib
import io
import unittest

from image_tags import image_tags, main


class ImageTagsTest(unittest.TestCase):
    def test_release_tag_gets_version_minor_and_latest(self) -> None:
        self.assertEqual(image_tags("v1.2.3"), ["1.2.3", "1.2", "latest"])
        self.assertEqual(image_tags("v0.10.0"), ["0.10.0", "0.10", "latest"])

    def test_prerelease_tag_gets_only_its_version(self) -> None:
        for tag in ["v1.2.3-rc.1", "v0.0.0-verify.2", "v1.2.3-0", "v1.2.3-alpha-1.x.7", "v1.2.3-01a", "v1.2.3--"]:
            with self.subTest(tag=tag):
                self.assertEqual(image_tags(tag), [tag[1:]])

    def test_other_values_are_rejected(self) -> None:
        rejected = [
            "1.2.3",  # no v
            "V1.2.3",
            "v1.2",
            "v1.2.3.4",
            "v01.2.3",  # leading zeros
            "v1.02.3",
            "v1.2.03",
            "v1.2.3-",  # empty prerelease identifiers
            "v1.2.3-rc..1",
            "v1.2.3-rc.",
            "v1.2.3-01",  # numeric prerelease identifier with a leading zero
            "v1.2.3-rc.01",
            "v1.2.3+build.1",  # build metadata
            "v1.2.3-rc.1+build",
            "v1.2.3-rc_1",
            "v1.2.3\n",
            "v１.2.3",  # digits outside ASCII
            "",
        ]
        for tag in rejected:
            with self.subTest(tag=tag):
                with self.assertRaises(ValueError):
                    image_tags(tag)

    def test_main_prints_one_tag_per_line(self) -> None:
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            self.assertEqual(main(["v1.2.3"]), 0)
        self.assertEqual(output.getvalue(), "1.2.3\n1.2\nlatest\n")

    def test_main_rejects_a_mistyped_tag_and_wrong_arguments(self) -> None:
        with contextlib.redirect_stderr(io.StringIO()) as error:
            self.assertEqual(main(["v1.2"]), 1)
            self.assertEqual(main([]), 2)
            self.assertEqual(main(["v1.2.3", "v1.2.4"]), 2)
        self.assertIn("not a version tag: v1.2", error.getvalue())


if __name__ == "__main__":
    unittest.main()
