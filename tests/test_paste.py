import io
import os
import sys
import time
import unittest
from contextlib import redirect_stdout
from unittest.mock import Mock, patch

from gi.repository import GLib

from src.infrastructure.paste import Paste, RestoreError


class PasteTest(unittest.TestCase):
    def setUp(self):
        self.session = Mock()
        self.session.call_sync.return_value.unpack.return_value = ("/session",)
        with patch.object(Paste, "_proxy", return_value=self.session):
            self.paste = Paste(Mock())
        self.paste._snapshot = Mock(return_value=b"old")
        self.paste.owned = True

    def run_paste(self):
        data = io.TextIOWrapper(io.BytesIO(b"new+"))
        with (
            patch.object(sys, "stdin", data),
            patch.object(sys, "argv", ["paste", "3"]),
        ):
            return self.paste.run()

    def test_exiting_voxa_keeps_the_clipboard_available_after_acceptance(self):
        reader, writer = os.pipe()

        def accept(loop):
            os.close(reader)
            self.accepted = time.monotonic()
            return True

        self.paste.action.invoke.side_effect = accept
        self.paste._restore = Mock()
        with os.fdopen(writer, "w") as output, redirect_stdout(output):
            self.assertTrue(self.run_paste())
        self.assertGreaterEqual(time.monotonic() - self.accepted, 0.49)
        self.paste._restore.assert_called_once_with(b"old")

    def test_failed_session_shutdown_preserves_the_restore_error(self):
        def call(method, *args):
            if method == "Stop" or self.paste.persisting:
                raise GLib.Error("Session unavailable")

        self.session.call_sync.side_effect = call
        self.paste.action.invoke.return_value = False
        with redirect_stdout(io.StringIO()), self.assertRaises(RestoreError):
            self.run_paste()

    def test_explicit_copy_waits_for_transfer_without_reading_the_old_clipboard(self):
        self.paste.action = None
        self.paste.loop = Mock()
        with (
            patch.object(sys, "stdin", io.TextIOWrapper(io.BytesIO(b"new"))),
            patch.object(sys, "argv", ["paste", "3", "--copy"]),
            patch.object(GLib, "timeout_add"),
        ):
            self.assertFalse(self.paste.run())
        self.paste.loop.run.assert_called_once()
        self.paste._snapshot.assert_not_called()
        self.assertEqual(self.paste.data, b"new")
