"""How busy an app is while nobody touches it, and how long it takes to answer. idle.py <app> <folder with the .msi> <report folder>"""
import ctypes, glob, json, os, secrets, socket, subprocess, sys, time
from ctypes import wintypes as w
app, msi_dir, out = sys.argv[1:4]; os.makedirs(out, exist_ok=True)
exe_name, ext = {"write": ("wordcraft", "docx"), "sheets": ("gridcraft", "csv"), "slides": ("deckcraft", "pptx"), "pdf": ("pdfcraft", "pdf")}[app]
assert subprocess.run(["msiexec", "/i", glob.glob(msi_dir + r"\**\*.msi", recursive=True)[0], "/qn", "/norestart"]).returncode == 0
exe = [p for r in (os.path.join(os.environ["LOCALAPPDATA"], "Programs", "Gradespace"), os.path.join(os.environ["ProgramFiles"], "Gradespace")) for p in glob.glob(r + rf"\**\{exe_name}.exe", recursive=True)][0]
docs = os.path.join(os.path.expanduser("~"), "Documents", "idle"); os.makedirs(docs, exist_ok=True); token = secrets.token_hex(32)
K = ctypes.WinDLL("kernel32"); K.GetProcessTimes.argtypes = [w.HANDLE] + [ctypes.POINTER(w.FILETIME)] * 4
def cpu(p):
    a, b, c, d = (w.FILETIME() for _ in range(4)); K.GetProcessTimes(int(p._handle), a, b, c, d); return sum((x.dwHighDateTime << 32 | x.dwLowDateTime) for x in (c, d)) / 1e7
print("INFO", os.environ.get("PROCESSOR_IDENTIFIER"), os.cpu_count(), "processors", flush=True)
def go(what):
    U = exe_name.upper(); p = subprocess.Popen([exe], env=dict(os.environ, **{U + "_CONTROL_PORT": "47391", U + "_CONTROL_TOKEN": token}), stderr=open(os.path.join(out, what + ".log"), "wb")); k = None; t = time.time()
    while not k and time.time() - t < 60:
        try: k = socket.create_connection(("127.0.0.1", 47391), timeout=8)
        except OSError: time.sleep(0.2)
    f = k.makefile("rb"); dead = []
    def call(m, a=None):
        if dead: return "gone"
        t = time.time()
        try: k.sendall((json.dumps({"id": 1, "token": token, "method": m, "params": a or {}}) + "\n").encode()); f.readline(); return round(time.time() - t, 2)
        except OSError: dead.append(1); return "no answer in 8 s"
    run = lambda c, a=None: call("engine.execute", {"command": c, "params": a or {}})
    call("auth", {"token": token}); time.sleep(3); path = os.path.join(docs, what + "." + ext)
    if app == "write":
        if "new" in what: run("file.new")
        if "text" in what: run("text.insert", {"text": "Dear team, this is a short letter."})
        if "saved" in what: run("file.save", {"path": path})
    elif app == "sheets" and what != "start": open(path, "w").write("a,b\n1,2\n"); call("app.open", {"path": path})
    elif app == "slides" and what != "start": run("file.new"); run("file.saveAs", {"path": path})
    line = []; last = cpu(p); asks = {"write": "document.getText"}.get(app, "file.info")
    for i in range(9):
        time.sleep(5); now = cpu(p); line.append(f"{(now - last) / 5 * 100:.0f}%"); last = now
        if i % 3 == 2: line.append(f"[answer {run(asks)}]")
    print(f"IDLE {app} {what}: " + " ".join(line), flush=True)
    p.kill(); p.wait(); time.sleep(2)
for s in {"write": ["start", "text", "text-saved", "new", "new-text-saved"], "pdf": ["start"]}.get(app, ["start", "saved"]): go(s)
