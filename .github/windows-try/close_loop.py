"""Opens an installed app, changes and saves a file and closes it, many times, to catch a close that hangs.
close_loop.py <app> <folder with the .msi> <report folder> <times>. On a hang: the stacks of every thread, then how long it takes."""
import glob, json, os, secrets, shutil, socket, subprocess, sys, time
app, msi_dir, out, times = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
fresh = len(sys.argv) > 5  # a new install, no settings and a longer session each time
os.makedirs(out, exist_ok=True)
exe_name, ext = {"write": ("wordcraft", "docx"), "sheets": ("gridcraft", "csv"), "slides": ("deckcraft", "pptx"), "pdf": ("pdfcraft", "pdf")}[app]
msi = glob.glob(msi_dir + r"\**\*.msi", recursive=True)[0]
assert subprocess.run(["msiexec", "/i", msi, "/qn", "/norestart"]).returncode == 0
roots = [os.path.join(os.environ["LOCALAPPDATA"], "Programs", "Gradespace"), os.path.join(os.environ["ProgramFiles"], "Gradespace")]
exe = [p for r in roots for p in glob.glob(r + rf"\**\{exe_name}.exe", recursive=True)][0]
PORT = 47391; token = secrets.token_hex(32); docs = os.path.join(os.path.expanduser("~"), "Documents", "loop"); os.makedirs(docs, exist_ok=True)
cdb = glob.glob(r"C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe"); print("INFO debugger", cdb, flush=True)
def picture():
    subprocess.run(["pwsh", "-NoProfile", "-Command", "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[Windows.Forms.Screen]::PrimaryScreen.Bounds; $m=New-Object Drawing.Bitmap $b.Width,$b.Height; [Drawing.Graphics]::FromImage($m).CopyFromScreen(0,0,0,0,$m.Size)"], capture_output=True)
def one(n):
    if fresh and n:
        subprocess.run(["msiexec", "/x", msi, "/qn", "/norestart"]); shutil.rmtree(os.path.join(os.environ["APPDATA"], "Gradespace Write"), ignore_errors=True); shutil.rmtree(os.path.join(os.environ["APPDATA"], "Gradespace"), ignore_errors=True)
        subprocess.run(["msiexec", "/i", msi, "/qn", "/norestart"])
    path = os.path.join(docs, f"{n}.{ext}"); err = open(os.path.join(out, f"{n}.log"), "wb")
    if app == "sheets": open(path, "w").write("a,b\n1,2\n")
    p = subprocess.Popen([exe], env=dict(os.environ, **{exe_name.upper() + "_CONTROL_PORT": str(PORT), exe_name.upper() + "_CONTROL_TOKEN": token}), stderr=err)
    k = None; t = time.time()
    while not k and time.time() - t < 60:
        try: k = socket.create_connection(("127.0.0.1", PORT), timeout=60)
        except OSError: time.sleep(0.2)
    f = k.makefile("rb")
    def call(m, a=None):
        k.sendall((json.dumps({"id": 1, "token": token, "method": m, "params": a or {}}) + "\n").encode())
        try: return f.readline()[:200]
        except OSError as e: return str(e)
    run = lambda c, a=None: call("engine.execute", {"command": c, "params": a or {}})
    call("auth", {"token": token}); time.sleep(3 if fresh else 0.5 + (n % 4)); fresh and picture()
    if app == "write": run("file.new"); run("text.insert", {"text": "Dear team"}); r = run("file.save", {"path": path})
    elif app == "sheets": call("app.open", {"path": path}); run("cell.set", {"cell": "B2", "input": "3"}); r = call("app.save")
    elif app == "slides": run("file.new"); r = run("file.saveAs", {"path": path})
    else: r = call("ui.command", {"id": "file.new"})
    time.sleep(n * 7 % 40 if fresh else n % 3); fresh and picture(); t = time.time(); q = call("ui.quit" if app == "pdf" else "app.quit")
    try: p.wait(12); return time.time() - t
    except subprocess.TimeoutExpired: pass
    print(f"HANG {n}: save {r} quit {q}", flush=True)
    if cdb:
        s = subprocess.run([cdb[0], "-pv", "-p", str(p.pid), "-y", r"srv*C:\sym*https://msdl.microsoft.com/download/symbols", "-c", ".reload; ~*k 40; qd"], capture_output=True, text=True, errors="replace", timeout=400)
        open(os.path.join(out, f"{n}-stacks.txt"), "w", encoding="utf8").write(s.stdout + s.stderr)
    try: p.wait(90); print(f"HANG {n}: ended by itself after {time.time()-t:.0f} s, code {p.returncode}", flush=True)
    except subprocess.TimeoutExpired: p.kill(); p.wait(); print(f"HANG {n}: never ended, {time.time()-t:.0f} s", flush=True)
    return None
took = [one(n) for n in range(times)]; ok = [x for x in took if x is not None]
print(f"RESULT {app}: {times} closes, {times-len(ok)} hung, slowest normal close {max(ok or [0]):.1f} s, usual {sorted(ok or [0])[len(ok)//2]:.1f} s")
sys.exit(len(ok) != times)
