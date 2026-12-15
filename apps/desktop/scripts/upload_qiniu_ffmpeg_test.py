import unittest
from unittest.mock import patch

import upload_qiniu_ffmpeg as mirror


class FFmpegPublisherTest(unittest.TestCase):
    def test_pins_cover_both_tools_and_notices(self):
        pins = mirror.manifest("https://oss.zaiwen.top")
        for target in ("win32-x64", "darwin-x64", "darwin-arm64", "linux-x64", "linux-arm64"):
            for name in (f"ffmpeg-{target}.gz", f"ffprobe-{target}.gz", f"{target}.LICENSE", f"{target}.README"):
                self.assertRegex(pins[name], r"^[0-9a-f]{64}$")

    @patch.object(mirror, "publish_with_retry")
    @patch.object(mirror, "fetch", return_value=b"unexpected")
    @patch.object(mirror, "required_env", return_value="https://oss.zaiwen.top")
    @patch("sys.argv", ["publish"])
    def test_bad_source_stops_before_upload(self, env, fetch, publish):
        with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
            mirror.main()
        publish.assert_not_called()

    @patch.object(mirror, "publish_with_retry")
    @patch.object(mirror, "verified_download")
    @patch.object(mirror, "required_env", return_value="https://oss.zaiwen.top")
    @patch("sys.argv", ["publish", "--verify-only"])
    @patch("builtins.print")
    def test_readback_needs_no_write_credentials(self, output, env, download, publish):
        mirror.main()
        env.assert_called_once_with("QINIU_DOMAIN")
        publish.assert_not_called()
        self.assertEqual(download.call_count, 20)
        for call in download.call_args_list:
            self.assertTrue(call.args[0].startswith("https://oss.zaiwen.top/releases/miniq/ffmpeg-static/"))
