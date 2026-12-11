"""End-to-end LAN co-authoring test with real Dexterity Sheets windows.

Starts a DexSheetsServer with a throw-away data folder, three desktop app instances (each with
its own control port), signs three different people in, and drives real editing through the
control channel: live propagation, conflicting edits, formatting, row inserts, undo, who-edited
attribution, a server crash with offline edits, persistence after restart, and sharing a file from
a project folder (the file keeps everyone's edits; opening it joins; stop sharing hands it back).

Run:  py -3 -I D:\\GridCraft\\tests\\lan_e2e.py [path\\to\\target\\release]
"""
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import zipfile

REL = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else os.path.join("target", "release"))
APP = next((os.path.join(REL, n) for n in ("DexteritySheets.exe", "gridcraft.exe") if os.path.exists(os.path.join(REL, n))), None)
SERVER = os.path.join(REL, "DexSheetsServer.exe")
PORT = 47900
# Rahul's PC is in the DDS domain: the server keys people by their account in lower case.
RAHUL = "dds\\rahul"
OUT = os.environ.get("E2E_OUT", os.path.join(os.getcwd(), "tests", "out"))
# Since GridCraft's control server moved into the framework (after 0.20.0) a control token is 64 hex
# characters, and file requests (open, save, screenshot) are confined to the automation roots the
# launch names: every file the test touches lives under one such folder.
FILES = os.path.realpath(tempfile.mkdtemp(prefix="dexsheets-e2e-files-"))
results = []
# Reconnect a window whose control connection has been idle this long (the server closes it at 30 s).
IDLE_RECONNECT_S = 20


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))
    print(("PASS " if ok else "FAIL ") + name + (f"  [{detail}]" if detail else ""), flush=True)


class App:
    def __init__(self, port, token, who, domain=None):
        self.port, self.token, self.who = port, token, who
        # A profile of its own: the real build keeps crash-recovery copies, settings and the
        # remembered server under %LOCALAPPDATA% and %APPDATA%, and the test must never leave
        # anything in the developer's own (their app would offer to recover it).
        self.profile = tempfile.mkdtemp(prefix=f"dexsheets-e2e-{who}-")
        # Each window is a different person: the app signs in as the Windows account it is
        # started with (USERNAME, no domain here), with a device key of its own in LOCALAPPDATA.
        env = dict(
            os.environ,
            GRIDCRAFT_CONTROL_TOKEN=token,
            LOCALAPPDATA=os.path.join(self.profile, "Local"),
            APPDATA=os.path.join(self.profile, "Roaming"),
            USERNAME=who,
        )
        # A PC in a domain signs in as DOMAIN\user: one person here does, as at the office (a
        # backslash in the account once broke Save in every shared workbook).
        if domain:
            env["USERDOMAIN"] = domain
        else:
            env.pop("USERDOMAIN", None)
        os.makedirs(env["LOCALAPPDATA"])
        os.makedirs(env["APPDATA"])
        roots = ["--automation-read-root", FILES, "--automation-write-root", FILES]
        self.proc = subprocess.Popen([APP, "--control", str(port), *roots], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.sock = None
        self.n = 0
        self.connect(60)

    def connect(self, wait_s):
        """Open (or reopen) the control connection and authenticate it."""
        if self.sock:
            try:
                self.sock.close()
            except OSError:
                pass
            self.sock = None
        deadline = time.time() + wait_s
        while time.time() < deadline:
            try:
                self.sock = socket.create_connection(("127.0.0.1", self.port), timeout=30)
                break
            except OSError:
                time.sleep(0.5)
        if not self.sock:
            raise RuntimeError(f"{self.who}: control port {self.port} never opened")
        self.f = self.sock.makefile("rw", encoding="utf-8", newline="\n")
        self.last = time.monotonic()
        self.call("auth", {"token": self.token}, raw=True)

    def call(self, method, params=None, raw=False):
        # The framework's control server (GridCraft after 0.20.0) closes a connection that has been
        # idle for 30 s. A window the test leaves alone that long (rahul's, while the server is
        # restarted) gets a fresh connection before its next request, so no request is ever sent
        # into a closed one and nothing is sent twice. A window that has quit still fails here.
        if not raw and time.monotonic() - self.last > IDLE_RECONNECT_S:
            self.connect(10)
        self.n += 1
        self.f.write(json.dumps({"id": self.n, "method": method, "params": params or {}}) + "\n")
        self.f.flush()
        line = self.f.readline()
        self.last = time.monotonic()
        r = json.loads(line)
        if not r.get("ok"):
            raise RuntimeError(f"{self.who} {method} {params}: {r.get('error')}")
        return r.get("result")

    def run(self, command, **params):
        return self.call("engine.execute", {"command": command, "params": params})

    def cell(self, a1):
        r = self.call("cell.get", {"cell": a1})
        return r

    def value(self, a1):
        r = self.cell(a1)
        return r.get("value") if isinstance(r, dict) else r

    def status(self):
        return self.run("collab.status")

    def shot(self, path):
        # Captured inside the automation root, then copied to where it is wanted.
        inside = os.path.join(FILES, os.path.basename(path))
        for _ in range(10):
            try:
                r = self.call("ui.screenshot", {"path": inside})
                shutil.copyfile(inside, path)
                return r
            except (RuntimeError, OSError):
                time.sleep(0.5)
        return None

    def close(self):
        try:
            self.proc.kill()
            self.proc.wait(timeout=10)
        except Exception:
            pass
        shutil.rmtree(self.profile, ignore_errors=True)


def wait(pred, timeout=15, step=0.05):
    end = time.time() + timeout
    last = None
    while time.time() < end:
        try:
            last = pred()
            if last:
                return last
        except Exception as e:  # keep polling through transient states
            last = e
        time.sleep(step)
    return None


def start_server(data):
    return subprocess.Popen([SERVER, "--data", data, "--port", str(PORT), "--name", "E2E test server"], stdout=subprocess.DEVNULL, stderr=open(os.path.join(data, "stderr.txt"), "a"))


def file_text(path):
    """Everything an .xlsx stores as text (cell strings and values), or "" while it can't be read."""
    try:
        with zipfile.ZipFile(path) as z:
            return "".join(z.read(n).decode("utf-8", "replace") for n in z.namelist() if n.endswith(".xml"))
    except (OSError, zipfile.BadZipFile, KeyError):
        return ""


def same_path(x, y):
    return bool(x and y) and os.path.normcase(os.path.abspath(x)) == os.path.normcase(os.path.abspath(y))


def shared_doc(app, path):
    """The shared workbook open in `app` that is the file at `path`."""
    return next((d for d in app.status()["docs"] if d.get("source") and same_path(d["source"]["path"], path)), None)


def server_text(data, name):
    """Everything the server's files hold for shared workbook `name`: snapshots and edit log."""
    books = os.path.join(data, "books")
    for bk in os.listdir(books):
        try:
            with open(os.path.join(books, bk, "book.json"), encoding="utf-8") as f:
                if json.load(f)["name"] != name:
                    continue
        except (OSError, ValueError, KeyError):
            continue
        out = ""
        for n in os.listdir(os.path.join(books, bk)):
            path = os.path.join(books, bk, n)
            if n.endswith(".xlsx"):
                out += file_text(path)
            elif n == "log.jsonl":
                with open(path, encoding="utf-8") as f:
                    out += f.read()
        return out
    return ""


def blank_share_regression(a, b, data):
    """The reported failure: user A types in a new workbook and shares it; user B opened it
    blank. The text is still being typed (not entered) when Share is clicked, and more is typed
    while the workbook is on its way to the server."""
    text = "Persist-7Q distinctive text"
    a.run("selection.set", range="A1")
    time.sleep(0.4)
    a.call("ui.text", {"text": text})
    ok = wait(lambda: (a.call("ui.inspect").get("editor") or {}).get("text") == text, timeout=5)
    check("A is typing in a new workbook (not entered yet)", ok)
    a.run("collab.share", name="Project Tracker")
    a.run("cell.set", cell="A2", input="typed while sharing")
    d = wait(lambda: next((x for x in a.status()["docs"] if x["book"] == "Project Tracker" and x["active"] and x["state"] == "synced"), None))
    check("A's workbook is shared and says synced only once the server has it", d, json.dumps(d))
    check("A's shared window has what was typed", a.value("A1") == text and a.value("A2") == "typed while sharing", f"A1={a.value('A1')!r} A2={a.value('A2')!r}")
    titles = [x["title"] for x in a.call("ui.inspect")["documents"]]
    check("no unshared copy is left behind in another window", titles.count("Book1") == 0 and titles.count("Project Tracker") == 1, str(titles))
    on_server = wait(lambda: text in server_text(data, "Project Tracker") and "typed while sharing" in server_text(data, "Project Tracker"))
    check("the server's own files hold the content (not just a workbook of that name)", on_server)
    wait(lambda: any(x["name"] == "Project Tracker" for x in b.status()["books"]))
    b.run("collab.open", book="Project Tracker")
    ok = wait(lambda: any(x["book"] == "Project Tracker" and x["active"] for x in b.status()["docs"]))
    got = (b.value("A1"), b.value("A2")) if ok else None
    check("B opens it with A's content, not blank", got == (text, "typed while sharing"), str(got))
    b.run("cell.set", cell="B1", input="from B")
    ok = wait(lambda: a.value("B1") == "from B")
    check("B's edit reaches A without reopening", ok)

    # Live typing: what A types shows in B's window as A types, before Enter (as in Slate).
    a.run("selection.set", range="C3")
    time.sleep(0.4)
    a.call("ui.text", {"text": "150-P-30"})

    def a_draft():
        return next((p for d in b.status()["docs"] if d["active"] for p in d["peers"] if p.get("draft")), None)

    p = wait(lambda: (lambda p: p if p and p["draft"] == "150-P-30" else None)(a_draft()), timeout=5, step=0.02)
    check("B sees A's typing live, before Enter", p and p.get("draftCell") == "C3", json.dumps(p or [d["peers"] for d in b.status()["docs"] if d["active"]]))
    a.call("ui.text", {"text": "02"})
    p = wait(lambda: (lambda p: p if p and p["draft"] == "150-P-3002" else None)(a_draft()), timeout=5, step=0.02)
    check("each further keystroke follows", p is not None, json.dumps(a_draft()))
    b.shot(os.path.join(OUT, "b-sees-a-typing.png"))
    a.call("ui.key", {"key": "Enter"})
    ok = wait(lambda: b.value("C3") == "150-P-3002" and a_draft() is None)
    check("Enter: the value arrives and the live draft goes", ok, json.dumps([b.value("C3"), a_draft()]))


def shared_files(a, b, c, data):
    """Sharing a workbook from wherever it is saved: the file keeps everyone's edits."""
    job = tempfile.mkdtemp(prefix="Job 12 ", dir=FILES)
    line = os.path.join(job, "Line list.xlsx")
    a.run("file.new")
    a.run("cell.set", cell="A1", input="Line No")
    a.run("cell.set", cell="A2", input="150-P-3001")
    a.run("file.saveAs", path=line)
    windows = len(a.call("ui.inspect")["documents"])
    a.run("collab.share")
    d = wait(lambda: (lambda d: d if d and d["active"] and d["file"] and d["file"]["saved"] else None)(shared_doc(a, line)))
    check("vikram shares a file from a project folder", d and same_path(d["file"]["path"], line), json.dumps(d and d["file"]))
    check("the shared workbook takes the file's window", len(a.call("ui.inspect")["documents"]) == windows)

    # Shared with the whole office (the default): everyone else is told (their Windows
    # notification), once.
    def shared_notices(app):
        h = (app.run("collab.notifications") or {}).get("history", [])
        return [n for n in h if n.get("kind") == "shared" and n.get("name") == "Line list"]

    ok = wait(lambda: shared_notices(b) and shared_notices(c))
    n = (shared_notices(b) or [{}])[0]
    check("anita and rahul are told vikram shared it", ok and n.get("by") == "Vikram" and n.get("permission") == "editor", json.dumps(n))
    time.sleep(1.0)
    check("each is told once, and vikram not at all", len(shared_notices(b)) == 1 and len(shared_notices(c)) == 1 and not shared_notices(a))

    # Anita opens the same file: she joins the live workbook instead of editing her own copy.
    b.call("app.open", {"path": line})
    ok = wait(lambda: (lambda d: d and d["active"])(shared_doc(b, line)))
    check("opening a file that is being shared joins it", ok)
    b.run("cell.set", cell="B2", input="anita was here")
    ok = wait(lambda: a.value("B2") == "anita was here")
    ok = ok and wait(lambda: "anita was here" in file_text(line), timeout=20)
    check("anita's edit is saved into vikram's file", ok)

    # Rahul picks it from the shared list, where it shows as vikram's file.
    book = next((x for x in c.status()["books"] if same_path(x.get("file"), line)), None)
    check("the shared list says which file it is", book is not None, json.dumps(book))
    if book:
        c.run("collab.open", book=book["id"])
        wait(lambda: shared_doc(c, line))
    c.run("cell.set", cell="C2", input="4242.5")
    wait(lambda: a.value("C2") in (4242.5, "4242.5"))
    a.run("file.save")
    check("Save writes the file at once", "4242.5" in file_text(line))
    # Save in a shared workbook by someone signed in as DOMAIN\user keeps a version on the
    # server with no error (it once failed with "os error 3": the backslash went into the
    # version's file name).
    c.run("file.save")
    found = wait(lambda: [f for root, _, fs in os.walk(os.path.join(data, "books")) for f in fs if f.endswith("-dds_rahul.xlsx")] or None)
    msg = (c.call("ui.inspect").get("message") or {}).get("text") or ""
    check("rahul (DDS\\rahul) saves the shared workbook: a version is kept, no error", found and "error" not in msg.lower(), msg or str(found))

    # Stop sharing: the file has every edit; the others are told and keep a copy.
    b.run("cell.set", cell="D2", input="last edit by anita")
    wait(lambda: a.value("D2") == "last edit by anita")
    a.run("collab.stopSharing")
    check("stop sharing leaves every edit in the file", "last edit by anita" in file_text(line) and "4242.5" in file_text(line))
    insp = a.call("ui.inspect")
    active = insp["documents"][insp["activeDocument"]]
    check("vikram's window is his file again", active["title"].startswith("Line list") and not active["dirty"], json.dumps(active))
    ok = wait(lambda: shared_doc(b, line) is None and "stopped sharing" in ((b.call("ui.inspect").get("message") or {}).get("text") or ""))
    check("anita is told it is no longer shared", ok)

    # Close and reopen: the file catches up with what the team did meanwhile.
    spool = os.path.join(job, "Spool list.xlsx")
    a.run("file.new")
    a.run("cell.set", cell="A1", input="Spool")
    a.run("file.saveAs", path=spool)
    a.run("collab.share")
    wait(lambda: (lambda d: d and d["file"] and d["file"]["saved"])(shared_doc(a, spool)))
    wait(lambda: any(same_path(x.get("file"), spool) for x in c.status()["books"]))
    c.run("collab.open", book=next(x["id"] for x in c.status()["books"] if same_path(x.get("file"), spool)))
    wait(lambda: shared_doc(c, spool))
    a.run("file.close", force=True, document=True)
    c.run("cell.set", cell="A2", input="added while vikram was away")
    time.sleep(1.0)
    check("a closed file is not written by anyone else", "added while vikram was away" not in file_text(spool))
    a.call("app.open", {"path": spool})
    ok = wait(lambda: (lambda d: d and d["active"] and d["file"] and d["file"]["saved"])(shared_doc(a, spool)))
    ok = ok and wait(lambda: "added while vikram was away" in file_text(spool), timeout=20)
    check("reopening the file rejoins it and brings it up to date", ok)

    # Another program changes the file: it is never overwritten.
    before = open(spool, "rb").read()
    later = time.time() + 120
    os.utime(spool, (later, later))
    a.run("cell.set", cell="A3", input="must not overwrite")
    d = wait(lambda: (lambda d: d if d and d["file"] and d["file"]["error"] else None)(shared_doc(a, spool)))
    check("a file changed by another program is not overwritten", d and open(spool, "rb").read() == before, d and d["file"]["error"])
    a.shot(os.path.join(OUT, "vikram-shared-file.png"))


def mentions(a, b, c, server):
    """@mentions: the person named in a comment is told, with the cell; nobody else is; someone
    signed out hears at their next sign-in; the notification opens the comment's cell."""

    def told(app):
        return [n for n in (app.run("collab.notifications") or {}).get("history", []) if n.get("kind") == "mention"]

    a.run("review.newComment", cell="E2", text="@Anita please check this length against the iso")
    got = wait(lambda: told(b) or None)
    n = got[0] if got else {}
    check(
        "anita is told vikram mentioned her, with the cell",
        n.get("by") == "Vikram" and n.get("cell") == "E2" and n.get("name") == "Line List 100" and "check this length" in n.get("text", ""),
        json.dumps(n),
    )
    time.sleep(1.0)
    check("rahul (not mentioned) and vikram (the author) are not told", not told(c) and not told(a), f"rahul={told(c)} vikram={told(a)}")

    # Anita follows the notification from elsewhere in the workbook.
    b.run("selection.set", cell="A1")
    b.run("collab.openLink", link=f"dexterity://open/{server}/{n.get('book')}?at={n.get('sheet')}!{n.get('cell')}")
    want = f"{n.get('sheet')}!E2"
    ok = wait(lambda: (lambda st: st if st.get("commentsPane") and any(d["active"] and d.get("at") == want for d in st["docs"]) else None)(b.status()))
    check("the notification opens the comment's cell and the Comments pane", ok, json.dumps([d.get("at") for d in b.status()["docs"]]))

    # Rahul is signed out when Anita mentions him in a reply: he is told when he signs back in.
    c.run("collab.signOut")
    wait(lambda: c.status()["status"] != "Online")
    b.run("review.replyComment", cell="E2", text="Checked, 12.5 m is right. Over to you @Rahul")
    time.sleep(1.0)
    c.run("collab.connect", server=server)
    got = wait(lambda: told(c) or None, timeout=30, step=0.25)
    n = got[0] if got else {}
    check("rahul, signed out, is told at his next sign-in", n.get("by") == "Anita" and "Over to you" in n.get("text", ""), json.dumps(n))
    time.sleep(1.0)
    check("anita's reply doesn't tell anita again", len(told(b)) == 1, json.dumps(told(b)))


def main():
    if not APP or not os.path.exists(SERVER):
        print("build first: app or server exe missing in", REL)
        sys.exit(2)
    os.makedirs(OUT, exist_ok=True)
    data = tempfile.mkdtemp(prefix="dexsheets-e2e-")
    # No accounts to create: Vikram is made the administrator by Windows account before anyone
    # connects; Anita and Rahul are trusted on first use as editors.
    subprocess.run([SERVER, "--data", data, "profile", "role", "vikram", "admin"], check=True, capture_output=True)
    srv = start_server(data)
    time.sleep(1.0)
    apps = []
    try:
        a = App(7981, "a" * 64, "vikram")
        b = App(7982, "b" * 64, "anita")
        c = App(7983, "c" * 64, "rahul", domain="DDS")
        apps = [a, b, c]
        server = f"127.0.0.1:{PORT}"

        for app in apps:
            app.run("collab.connect", server=server)
        ok = all(wait(lambda app=app: app.status()["status"] == "Online") for app in apps)
        check("three people signed in with their Windows accounts, no password", ok)
        st = a.status()
        check("signed in as the Windows account, with a device code", st.get("me") == "vikram" and st.get("account") == "vikram" and len(st.get("device") or "") == 9, json.dumps({k: st.get(k) for k in ("me", "account", "device")}))
        for app, shown in [(a, "Vikram"), (b, "Anita"), (c, "Rahul")]:
            app.run("collab.setDisplay", display=shown)
        time.sleep(0.5)
        blank_share_regression(a, b, data)

        a.run("collab.create", name="Line List 100")
        ok = wait(lambda: any(d["book"] == "Line List 100" and d["active"] for d in a.status()["docs"]))
        check("vikram created a shared workbook", ok)
        for app in (b, c):
            wait(lambda app=app: any(x["name"] == "Line List 100" for x in app.status()["books"]))
            app.run("collab.open", book="Line List 100")
        ok = all(wait(lambda app=app: any(d["book"] == "Line List 100" and d["active"] for d in app.status()["docs"])) for app in (b, c))
        check("anita and rahul opened it", ok)

        # Live propagation and latency.
        a.run("cell.set", cell="A1", input="Line No")
        a.run("cell.set", cell="B1", input="Size (in)")
        a.run("cell.set", cell="C1", input="Length (m)")
        a.run("cell.set", cell="D1", input="Weight (kg)")
        t0 = time.time()
        a.run("cell.set", cell="A2", input="100-P-2001-A1A")
        got = wait(lambda: b.value("A2") == "100-P-2001-A1A", timeout=10, step=0.01)
        lat = (time.time() - t0) * 1000
        check("edit reaches another window", got, f"{lat:.0f} ms including polling")
        a.run("cell.set", cell="C2", input="12.5")
        a.run("cell.set", cell="D2", input="=C2*28.26")
        ok = wait(lambda: abs(float(c.value("D2") or 0) - 353.25) < 1e-9)
        check("formula result arrives (=C2*28.26 -> 353.25)", ok, str(c.value("D2")))
        # Someone else changes the precedent; dependents recalculate everywhere.
        b.run("cell.set", cell="C2", input="10")
        ok = wait(lambda: abs(float(a.value("D2") or 0) - 282.6) < 1e-9) and wait(lambda: abs(float(c.value("D2") or 0) - 282.6) < 1e-9)
        check("remote precedent change recalculates dependents", ok, f"A={a.value('D2')} C={c.value('D2')}")

        # Who edited what.
        le = wait(lambda: (lambda r: r if r and r.get("user") == "anita" else None)(c.run("collab.lastEdit", cell="C2")))
        check("C2 attributed to anita", le, json.dumps(le))
        le = c.run("collab.lastEdit", cell="A2")
        check("A2 attributed to vikram", le and le.get("user") == "vikram", json.dumps(le))

        # Simultaneous edits to the same cell converge.
        b.run("cell.set", cell="B2", input="6")
        c.run("cell.set", cell="B2", input="8")
        # Every window ends on the same value (a slow runner may need more than a second).
        wait(lambda: len({str(x.value("B2")) for x in apps}) == 1, timeout=15, step=0.25)
        vals = [x.value("B2") for x in apps]
        check("conflicting edits converge on one value", len(set(map(str, vals))) == 1, str(vals))

        # Formatting and structure.
        c.run("home.bold", range="A1:D1", on=True)
        ok = wait(lambda: (b.cell("A1").get("style") or {}).get("font", {}).get("bold") or "bold" in json.dumps(b.cell("A1")).lower())
        check("bold header reaches others", ok)
        c.run("home.insertRows", rows="2:2")
        ok = wait(lambda: a.value("A3") == "100-P-2001-A1A" and b.value("A3") == "100-P-2001-A1A")
        check("row insert moves data for everyone", ok, f"A3={a.value('A3')}")
        ok = wait(lambda: abs(float(a.value("D3") or 0) - 282.6) < 1e-9)
        check("formula follows the inserted row", ok, str(a.cell("D3")))

        # Undo only takes back your own edit.
        a.run("cell.set", cell="A10", input="vikram's note")
        b.run("cell.set", cell="A11", input="anita's note")
        wait(lambda: a.value("A11") == "anita's note")
        a.run("edit.undo")
        ok = wait(lambda: b.value("A10") in (None, "") and b.value("A11") == "anita's note")
        check("undo reverts only vikram's own edit", ok, f"A10={b.value('A10')!r} A11={b.value('A11')!r}")

        # Presence: anita sees where rahul is.
        c.run("selection.set", range="C5:D7")
        ok = wait(lambda: any(p["user"] == RAHUL and p["range"] == "C5:D7" for d in b.status()["docs"] for p in d["peers"]))
        check("anita sees rahul's selection", ok)
        b.shot(os.path.join(OUT, "anita-sees-rahul.png"))

        # Server crash: edits made offline are kept and sent after it comes back.
        srv.kill()
        srv.wait()
        wait(lambda: a.status()["status"].startswith("Reconnecting"), timeout=30)
        a.run("cell.set", cell="A20", input="typed while the server was down")
        pend = next(d["pending"] for d in a.status()["docs"] if d["book"] == "Line List 100")
        check("offline edit is held", pend >= 1, f"pending={pend}")
        srv = start_server(data)
        ok = wait(lambda: b.value("A20") == "typed while the server was down", timeout=60, step=0.25)
        check("offline edit delivered after the server restarts", ok)

        # Persistence: a fresh sign-in after another restart sees everything.
        srv.kill()
        srv.wait()
        srv = start_server(data)
        wait(lambda: all(x.status()["status"] == "Online" for x in apps), timeout=60, step=0.25)
        time.sleep(1.0)
        reads = [x.call("sheet.read", {"range": "A1:D20"}) for x in apps]
        check("all three windows identical after two restarts", reads[0] == reads[1] == reads[2])
        hist_path = None
        for root, _, files in os.walk(os.path.join(data, "books")):
            if "audit.jsonl" in files and "book.json" in files:
                with open(os.path.join(root, "book.json"), encoding="utf-8") as f:
                    if json.load(f).get("name") == "Line List 100":
                        hist_path = os.path.join(root, "audit.jsonl")
        lines = open(hist_path, encoding="utf-8").read().splitlines() if hist_path else []
        users = {json.loads(l)["user"] for l in lines}
        check("server audit trail names every editor", {"vikram", "anita", RAHUL} <= users, f"{len(lines)} audit lines, users={sorted(users)}")
        a.shot(os.path.join(OUT, "vikram-window.png"))
        mentions(a, b, c, server)
        shared_files(a, b, c, data)
        time.sleep(1.5)
    finally:
        for x in apps:
            x.close()
        try:
            srv.kill()
        except Exception:
            pass
        shutil.copytree(data, os.path.join(OUT, "server-data"), dirs_exist_ok=True)
        shutil.rmtree(data, ignore_errors=True)
    passed = sum(1 for _, ok, _ in results if ok)
    print(f"\n{passed}/{len(results)} checks passed")
    with open(os.path.join(OUT, "results.json"), "w", encoding="utf-8") as f:
        json.dump([{"check": n, "ok": o, "detail": d} for n, o, d in results], f, indent=2)
    sys.exit(0 if passed == len(results) else 1)


if __name__ == "__main__":
    main()
