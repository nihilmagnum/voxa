import os
import select
import sys
import time
from contextlib import suppress

from gi.repository import Gio, GLib


class PasteAction:
    def __init__(self, owner, path, index):
        session = Gio.bus_get_sync(Gio.BusType.SESSION)
        (address,) = session.call_sync(
            "org.a11y.Bus",
            "/org/a11y/bus",
            "org.a11y.Bus",
            "GetAddress",
            None,
            None,
            Gio.DBusCallFlags.NONE,
            500,
            None,
        ).unpack()
        self.bus = Gio.DBusConnection.new_for_address_sync(
            address,
            Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT
            | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION,
            None,
            None,
        )
        self.owner = owner
        self.path = path
        self.index = int(index)
        self.accepted = None

    def invoke(self, loop):
        # Тайм-аут D-Bus не отменяет действие в приложении. Оно может вставить уже восстановленный текст.
        self.bus.call(
            self.owner,
            self.path,
            "org.a11y.atspi.Action",
            "DoAction",
            GLib.Variant("(i)", (self.index,)),
            None,
            Gio.DBusCallFlags.NO_AUTO_START,
            GLib.MAXINT,
            None,
            self._done,
            loop,
        )
        loop.run()
        return self.accepted

    def _done(self, bus, result, loop):
        try:
            (self.accepted,) = bus.call_finish(result).unpack()
        except GLib.Error:
            self.accepted = None
        loop.quit()


class RestoreError(Exception):
    pass


class Paste:
    service = "org.gnome.Mutter.RemoteDesktop"
    mime = "text/plain;charset=utf-8"
    formats = frozenset(
        {
            mime,
            "text/plain",
            "UTF8_STRING",
            "STRING",
            "TEXT",
            "TARGETS",
            "TIMESTAMP",
            "MULTIPLE",
            "SAVE_TARGETS",
            "chromium/x-source-url",
            "chromium/x-internal-source-rfh-token",
        }
    )

    def __init__(self, action):
        self.action = action
        desktop = self._proxy("/org/gnome/Mutter/RemoteDesktop", self.service)
        (path,) = self._call(desktop, "CreateSession").unpack()
        self.session = self._proxy(path, self.service + ".Session")
        self.session.connect("g-signal", self._signal)
        self.types = None
        self.owned = False
        self.persisting = False
        self.transferred = False
        self.data = b""
        self.loop = GLib.MainLoop()

    def run(self):
        try:
            self._call(self.session, "Start")
            self._call(self.session, "EnableClipboard", GLib.Variant("(a{sv})", ({},)))
            self._dispatch()
            size = int(sys.argv[1])
            if self.action is None:
                text = sys.stdin.buffer.read(size)
                return len(text) == size and self._persist(text)
            original = self.types
            previous = self._snapshot()
            if previous is None:
                return False
            print("+", end="", flush=True)
            text = sys.stdin.buffer.read(size)
            self._dispatch()
            if len(text) != size or self.types is not original:
                return False
            try:
                return self._paste(text)
            finally:
                self._restore(previous)
        finally:
            with suppress(GLib.Error):
                self._call(self.session, "Stop")

    def _paste(self, text):
        self._offer(text)
        if not self.owned:
            return False
        print("?", end="", flush=True)
        command = sys.stdin.buffer.read(1)
        self._dispatch()
        if command != b"+":
            return False
        accepted = self.owned and self.action.invoke(self.loop)
        if accepted is None:
            return False
        if not accepted:
            print("N", end="", flush=True)
            return False
        # После выхода Voxa приложение ещё может запросить содержимое буфера.
        with suppress(BrokenPipeError):
            os.write(sys.stdout.fileno(), b"S")
        GLib.timeout_add(500, self.loop.quit)
        self.loop.run()
        return True

    def _persist(self, text):
        self.persisting = True
        self._offer(text)
        # GNOME запрашивает копию для хранения после закрытия сеанса.
        if self.owned and not self.transferred:
            GLib.timeout_add(500, self.loop.quit)
            self.loop.run()
        return self.owned and self.transferred

    def _restore(self, previous):
        for _ in range(2):
            self._dispatch()
            if not self.owned:
                return
            try:
                if self._persist(previous) or not self.owned:
                    return
            except (GLib.Error, OSError):
                continue
        raise RestoreError

    def _snapshot(self):
        if self.types is None:
            try:
                with self._stream("SelectionRead", "(s)", self.mime, "rb"):
                    return None
            except GLib.Error as error:
                if error.matches(Gio.dbus_error_quark(), Gio.DBusError.FILE_NOT_FOUND):
                    return b""
                raise
        if not self.types.issubset(self.formats):
            return None
        mime = next(
            (t for t in (self.mime, "text/plain", "UTF8_STRING") if t in self.types),
            None,
        )
        if not mime:
            return None
        with self._stream("SelectionRead", "(s)", mime, "rb") as stream:
            data = bytearray()
            deadline = time.monotonic() + 0.5
            while len(data) <= 1024 * 1024:
                self._wait(stream, deadline, writing=False)
                chunk = stream.read(65536)
                if not chunk:
                    return bytes(data)
                data.extend(chunk)
        return None

    def _signal(self, _session, _sender, name, args):
        if name == "SelectionOwnerChanged":
            (options,) = args.unpack()
            self.owned = options.get("session-is-owner", False)
            types = options.get("mime-types", [])
            self.types = set(types[0] if isinstance(types, tuple) else types)
            if not self.owned:
                self.loop.quit()
        elif name == "SelectionTransfer":
            _, serial = args.unpack()
            try:
                self._transfer(serial)
            except (GLib.Error, OSError):
                return
            self.transferred = True
            if self.persisting:
                self.loop.quit()

    def _transfer(self, serial):
        success = False
        try:
            with self._stream("SelectionWrite", "(u)", serial, "wb") as stream:
                pending = memoryview(self.data)
                deadline = time.monotonic() + 0.5
                while pending:
                    self._wait(stream, deadline, writing=True)
                    pending = pending[stream.write(pending[:4096]) :]
                success = True
        finally:
            self._call(
                self.session,
                "SelectionWriteDone",
                GLib.Variant("(ub)", (serial, success)),
            )

    def _offer(self, data):
        self.data = data
        self.transferred = False
        formats = GLib.Variant("as", [self.mime, "text/plain"])
        options = GLib.Variant("(a{sv})", ({"mime-types": formats},))
        self._call(self.session, "SetSelection", options)
        self._dispatch()

    def _stream(self, method, signature, value, mode):
        reply, files = self.session.call_with_unix_fd_list_sync(
            method,
            GLib.Variant(signature, (value,)),
            Gio.DBusCallFlags.NONE,
            500,
            None,
            None,
        )
        return os.fdopen(files.get(reply.unpack()[0]), mode, buffering=0)

    @staticmethod
    def _wait(stream, deadline, writing):
        timeout = deadline - time.monotonic()
        if timeout <= 0 or not any(
            select.select(
                [] if writing else [stream], [stream] if writing else [], [], timeout
            )
        ):
            raise TimeoutError("Clipboard transfer timed out")

    @staticmethod
    def _dispatch():
        context = GLib.MainContext.default()
        while context.pending():
            context.iteration(False)

    @classmethod
    def _proxy(cls, path, interface):
        return Gio.DBusProxy.new_for_bus_sync(
            Gio.BusType.SESSION,
            Gio.DBusProxyFlags.DO_NOT_LOAD_PROPERTIES,
            None,
            cls.service,
            path,
            interface,
            None,
        )

    @staticmethod
    def _call(proxy, method, args=None):
        return proxy.call_sync(method, args, Gio.DBusCallFlags.NO_AUTO_START, 500, None)


if __name__ == "__main__":
    try:
        action = None if sys.argv[2:] == ["--copy"] else PasteAction(*sys.argv[2:])
        sys.exit(0 if Paste(action).run() else 1)
    except RestoreError:
        sys.exit(2)
    except (GLib.Error, OSError):
        sys.exit(1)
