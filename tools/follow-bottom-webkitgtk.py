#!/usr/bin/env python3
"""The follow-bottom fixture in a real WebKitGTK web view (the engine of Hubchat on Linux and on the Frame).

Advisory job of .github/workflows/build-linux.yml (docs/follow-bottom.md; user 2026-12-08, decision 5). It loads the
pages tools/follow-bottom-page.mjs built (desktop 1280x800, Android 412x800) from file:// in a WebKit2 web view on a
virtual display, runs the fixture's steps and reports its checks. At zoom 1 it runs every step; at page zoom 1.25
and 1.5 the steps that depend on how positions round.

What it shows: what the module decides from the layout, rounding, observers and scroll events of WebKitGTK itself.
What it cannot show: real touches, kinetic scrolling, the overlay scrollbar under a finger, the on-screen keyboard.
The fixture's input is script-made events; those belong to the check on the device. (WebKit scrolls an element on
a script-made wheel event, which Chromium does not: the fixture measures that on a plain scroller, and the result
carries it as `facts`.)

  xvfb-run -a python3 tools/follow-bottom-webkitgtk.py <pages folder> <result.json>

Exit 0: every check passed. 1: a check failed. 2: it could not run.
"""
import json
import os
import sys
import traceback

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import GLib, Gtk, WebKit2  # noqa: E402

LAYOUTS = [("desktop", 1280, 800), ("android", 412, 800)]
ZOOMS = [1.0, 1.25, 1.5]
# the steps whose outcome depends on how positions round (tools/follow-bottom-electron.cjs runs the same ones at
# its fractional scales)
ROUNDING = ["return-short", "placeholder", "wheel-notch", "tiny-touch", "past-the-end", "no-input-up", "nudge-while-typing", "idle-writes"]
STEP_SECONDS = 90
RUN_SECONDS = 15 * 60


def narrowed(name):
    """A comma list from the environment that narrows a local run (FOLLOW_LAYOUTS, FOLLOW_ZOOMS, FOLLOW_STEPS).
    The job sets none of them: it runs everything."""
    return [s.strip() for s in os.environ.get(name, "").split(",") if s.strip()]


def evaluate(view, script, done):
    """Run `script` in the page; done(text, error) gets its value as text."""

    def finish(source, result, _data):
        try:
            if hasattr(source, "evaluate_javascript_finish") and newer:
                value = source.evaluate_javascript_finish(result)
            else:
                value = source.run_javascript_finish(result).get_js_value()
            done(value.to_string() if value is not None else "", None)
        except Exception as e:  # GLib.Error: the script threw, or the page is gone
            done(None, str(e))

    newer = hasattr(view, "evaluate_javascript")
    try:
        if newer:
            view.evaluate_javascript(script, -1, None, None, None, finish, None)
        else:
            view.run_javascript(script, None, finish, None)
    except Exception as e:
        done(None, str(e))


def drive(steps, on_end):
    """Run a generator on the GLib main loop. It yields ("js", view, script) and gets (text, error) back, or
    ("sleep", milliseconds)."""

    def advance(value=None):
        try:
            request = steps.send(value)
        except StopIteration:
            on_end(None)
            return
        except Exception:
            on_end(traceback.format_exc())
            return
        if request[0] == "js":
            evaluate(request[1], request[2], lambda text, error: advance((text, error)))
        else:
            GLib.timeout_add(int(request[1]), lambda: (advance(None), False)[1])

    advance()


def run(pages, results):
    only_layouts, only_zooms, only_steps = narrowed("FOLLOW_LAYOUTS"), [float(z) for z in narrowed("FOLLOW_ZOOMS")], narrowed("FOLLOW_STEPS")
    for layout, width, height in LAYOUTS:
        for zoom in ZOOMS:
            if (only_layouts and layout not in only_layouts) or (only_zooms and zoom not in only_zooms):
                continue
            entry = {"layout": layout, "zoom": zoom, "checks": [], "steps": [], "error": None}
            results.append(entry)
            window = Gtk.Window()
            # a zoomed page keeps its layout size: the window grows with the zoom
            window.set_default_size(int(round(width * zoom)), int(round(height * zoom)))
            view = WebKit2.WebView()
            settings = view.get_settings()
            settings.set_hardware_acceleration_policy(WebKit2.HardwareAccelerationPolicy.NEVER)
            settings.set_enable_write_console_messages_to_stdout(True)
            # the pages are local files that load their own script, stylesheets and blob pictures
            settings.set_allow_file_access_from_file_urls(True)
            settings.set_allow_universal_access_from_file_urls(True)
            view.set_zoom_level(zoom)
            if hasattr(view, "set_is_muted"):
                view.set_is_muted(True)  # the fixture plays nothing; a test run is silent anyway
            window.add(view)
            window.show_all()
            view.load_uri("file://" + os.path.join(pages, layout + ".html") + "?platform=" + layout)
            try:
                # the fixture is ready when it has published its steps
                waited, ready = 0, False
                while waited < 40000:
                    text, error = yield ("js", view, "window.followFixtureError ? 'ERROR ' + window.followFixtureError : (window.followFixture ? JSON.stringify(window.followFixture.steps) : '')")
                    if text and text.startswith("ERROR "):
                        raise RuntimeError(text)
                    if text:
                        ready = True
                        break
                    yield ("sleep", 200)
                    waited += 200
                if not ready:
                    raise RuntimeError("the fixture did not start")
                names = json.loads(text)
                if zoom != 1.0:
                    names = [n for n in names if n in ROUNDING]
                if only_steps:
                    names = [n for n in names if n in only_steps]
                for name in names:
                    start = "window.__followRun = ''; window.followFixture.step(%s).then(function (v) { window.__followRun = JSON.stringify({ ok: true, value: v === undefined ? null : v }); }, function (e) { window.__followRun = JSON.stringify({ ok: false, error: String(e) }); }); 'started'" % json.dumps(name)
                    text, error = yield ("js", view, start)
                    if error:
                        raise RuntimeError("step " + name + " did not start: " + error)
                    waited, outcome = 0, ""
                    while waited < STEP_SECONDS * 1000:
                        yield ("sleep", 100)
                        waited += 100
                        outcome, error = yield ("js", view, "window.__followRun || ''")
                        if outcome:
                            break
                    entry["steps"].append({"step": name, "outcome": json.loads(outcome) if outcome else {"ok": False, "error": "no answer in %d s" % STEP_SECONDS}})
                    print("%s zoom %s %s: %s" % (layout, zoom, name, (outcome or "no answer")[:300]), flush=True)
                text, error = yield ("js", view, "JSON.stringify({ checks: window.followFixture.checks, dpr: window.devicePixelRatio, view: [window.innerWidth, window.innerHeight], engine: navigator.userAgent, facts: window.followFixture.engine || null })")
                if error or not text:
                    raise RuntimeError("the checks could not be read: " + str(error))
                entry.update(json.loads(text))
            except Exception as e:
                entry["error"] = str(e)
                print("%s zoom %s: %s" % (layout, zoom, e), flush=True)
            window.destroy()
            yield ("sleep", 200)


def main():
    if len(sys.argv) != 3:
        print(__doc__)
        return 2
    pages, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    for layout, _w, _h in LAYOUTS:
        if not os.path.isfile(os.path.join(pages, layout + ".html")):
            print("no " + layout + ".html in " + pages)
            return 2
    results, state = [], {"crash": None}

    def end(crash):
        state["crash"] = crash
        Gtk.main_quit()

    def too_long():
        end("no end after %d s" % RUN_SECONDS)
        return False

    GLib.timeout_add_seconds(RUN_SECONDS, too_long)
    drive(run(pages, results), end)
    Gtk.main()

    failed = []
    for r in results:
        where = "%s zoom %s" % (r["layout"], r["zoom"])
        if r["error"]:
            failed.append(where + ": " + r["error"])
        if not r["checks"] and not r["error"]:
            failed.append(where + ": no check ran")
        for c in r["checks"]:
            if not c.get("ok"):
                failed.append(where + ": " + c.get("name", "?") + " " + json.dumps(c.get("detail"))[:400])
    if state["crash"]:
        failed.append("the run broke: " + state["crash"])
    ran = sum(len(r["checks"]) for r in results)
    version = "%d.%d.%d" % (WebKit2.get_major_version(), WebKit2.get_minor_version(), WebKit2.get_micro_version())
    with open(out, "w", encoding="utf-8") as f:
        json.dump({"passed": not failed and ran > 0, "webkitgtk": version, "checks": ran, "failed": failed, "results": results}, f, indent=1)
    print("WebKitGTK %s: %d checks, %d failed" % (version, ran, len(failed)))
    for line in failed:
        print("FAILED " + line)
    if state["crash"] or ran == 0:
        return 2
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
