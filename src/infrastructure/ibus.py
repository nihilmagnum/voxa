import sys

import gi

try:
    gi.require_version("IBus", "1.0")
except ValueError:
    print("-", end="", flush=True)
    sys.exit(1)
from gi.repository import GLib, IBus


class DictationEngine(IBus.Engine):
    name = "voxa-dictation"
    focused = None

    def __init__(self):
        super().__init__(
            connection=IBus.Bus.new().get_connection(),
            object_path="/org/freedesktop/IBus/Engine/Voxa",
            active_surrounding_text=False,
        )

    def do_focus_in(self):
        DictationEngine.focused = self

    def do_focus_out(self):
        DictationEngine.focused = None

    def input_kind(self):
        purpose, hints = self.get_content_type()
        if purpose in (
            IBus.InputPurpose.PASSWORD,
            IBus.InputPurpose.PIN,
            IBus.InputPurpose.DIGITS,
            IBus.InputPurpose.NUMBER,
        ):
            return None
        if hints & (IBus.InputHints.HIDDEN_TEXT | IBus.InputHints.PRIVATE):
            return None
        return "T" if purpose == IBus.InputPurpose.TERMINAL else "+"


class Insertion:
    def __init__(self):
        self.bus = IBus.Bus.new()
        self.loop = GLib.MainLoop()
        self.committed = False
        self.engine = None
        self.restored = True

    def run(self):
        if not self.bus.is_connected():
            return False
        previous = self.bus.get_global_engine()
        self.context = self.bus.current_input_context()
        if not previous or not self.context:
            return False
        factory = IBus.Factory.new(self.bus.get_connection())
        factory.add_engine(DictationEngine.name, DictationEngine.__gtype__)
        component = IBus.Component.new(
            "org.freedesktop.IBus.Voxa", "Voxa", "1", "", "", "", "", ""
        )
        component.add_engine(
            IBus.EngineDesc.new(
                DictationEngine.name, "Voxa", "Voxa", "other", "", "", "", "default"
            )
        )
        if not self.bus.register_component(component):
            return False
        try:
            self.bus.set_global_engine_async(
                DictationEngine.name, 1200, None, self._ready
            )
            GLib.timeout_add(2000, self.loop.quit)
            self.loop.run()
        finally:
            try:
                self.restored = self._restore(previous)
            except GLib.Error:
                self.restored = False
        return self.committed

    def _ready(self, bus, result):
        try:
            if bus.set_global_engine_async_finish(result):
                GLib.idle_add(self._request_text)
                return
        except GLib.Error:
            pass
        self.loop.quit()

    def _request_text(self):
        self.engine = DictationEngine.focused
        self.kind = self.engine.input_kind() if self.engine else None
        if not self.kind:
            self.loop.quit()
            return False
        sys.stdout.write(self.kind)
        sys.stdout.flush()
        GLib.io_add_watch(
            sys.stdin, GLib.PRIORITY_DEFAULT, GLib.IO_IN | GLib.IO_HUP, self._insert
        )
        return False

    def _insert(self, stream, _condition):
        text = stream.buffer.read().decode("utf-8")
        if (
            text
            and self.engine is DictationEngine.focused
            and self.engine.input_kind() == self.kind
            and self.bus.current_input_context() == self.context
        ):
            self.engine.commit_text(IBus.Text.new_from_string(text))
            self.committed = True
        self.loop.quit()
        return False

    def _restore(self, previous):
        current = self.bus.get_global_engine()
        if current and current.get_name() != DictationEngine.name:
            previous = current
        # При отключении временного компонента IBus может сбросить даже уже восстановленную раскладку.
        self.bus.destroy()
        bus = IBus.Bus.new()
        if bus.set_global_engine(previous.get_name()):
            return True
        current = bus.get_global_engine()
        return bool(current and current.get_name() == previous.get_name())


if __name__ == "__main__":
    IBus.init()
    insertion = Insertion()
    if insertion.run():
        print("S", end="", flush=True)
    elif not insertion.restored:
        print("R", end="", flush=True)
    elif not insertion.engine:
        # Только отсутствие метода ввода разрешает резервную вставку.
        print("-", end="", flush=True)
    elif insertion.kind:
        print("N", end="", flush=True)
    if not insertion.restored:
        sys.exit(2)
    sys.exit(0 if insertion.committed else 1)
