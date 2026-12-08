from pathlib import Path
from datetime import datetime, timezone
import hashlib
import json
import os
import subprocess
import sys

BASE = "2c1c8a0d963b130e44be94b6b224a4d2174c0b7b"
FIX = "7735fd8ddf6390f4f1ce540a61bc5b8045d26852"
EVIDENCE = Path("verification-589")
EVIDENCE.mkdir(exist_ok=True)
MODE = sys.argv[1]
if MODE == "head-agents":
    FIX = "e35cd2f3eb7060d1b2a4766171ed448fd616a0b2"
    MODE = "agent-tests"
host = subprocess.check_output(["rustc", "-vV"], text=True)
assert "host: x86_64-pc-windows-msvc" in host
assert subprocess.check_output(["git","rev-parse","HEAD"],text=True).strip() == FIX

def cargo(name, args, diagnostics=False):
    messages = []
    with (EVIDENCE / (name + ".log")).open("w",encoding="utf8") as log:
        command = ["cargo", *args]
        print("RUN", command, flush=True)
        proc = subprocess.Popen(command,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,
                                text=True,encoding="utf8",errors="replace")
        for line in proc.stdout:
            if diagnostics:
                try: data = json.loads(line)
                except ValueError: data = None
                if data is not None:
                    if data.get("reason") != "compiler-message": continue
                    message = data["message"]
                    if message.get("level") == "error": messages.append(message)
                    line = message.get("rendered") or message["message"]
            log.write(line)
            print(line,end="",flush=True)
        rc = proc.wait()
    print(name, "exit", rc, flush=True)
    return rc, messages

def write(name, data):
    (EVIDENCE / (name + ".json")).write_text(json.dumps(data, indent=2),encoding="utf8")

if MODE == "control":
    subprocess.run(["git", "merge-base", "--is-ancestor", BASE, FIX], check=True)
    subprocess.run(["git","checkout","--detach",BASE],check=True)
    try:
        rc, errors = cargo("control", ["check","--locked","-j1","-p","tauminus-ssh","--target","x86_64-pc-windows-msvc","--message-format=json"], True)
        mismatch = any((m.get("code") or {}).get("code") == "E0308"
                       and "bool" in (m.get("rendered") or "") and "u8" in (m.get("rendered") or "")
                       and any(s["file_name"].replace(chr(92),"/").endswith("tauminus-ssh/src/windows_agent.rs")
                               and any("GetUserNameExA" in t["text"] for t in s["text"])
                               for s in m["spans"]) for m in errors)
        write("control", {"sha":BASE,"host":host,"exit":rc,"expected_mismatch":mismatch,"errors":errors})
        if not (rc != 0 and mismatch): raise RuntimeError("did not observe the reviewed MSVC diagnostic")
    finally:
        subprocess.run(["git","checkout","--detach",FIX],check=True)
else:
    cmds={
       "adapter":["check","--locked","-j1","-p","tauminus-ssh","--target","x86_64-pc-windows-msvc"],
       "agent-tests":["test","--locked","-j1","-p","tauminus-ssh","--test","windows_agents","--","--test-threads=1"],
       "workspace-check":["check","--workspace","--all-targets","--locked","-j1"],
       "workspace-tests":["test","--workspace","--locked","-j1","--no-fail-fast","--","--test-threads=1"],
    }
    Path("apps/desktop/dist").mkdir(exist_ok=True,parents=True)
    before=hashlib.sha256(Path("Cargo.lock").read_bytes()).hexdigest()
    started=datetime.now(timezone.utc).isoformat()
    rc,_=cargo(MODE,cmds[MODE])
    data={"sha":FIX,"host":host,"args":cmds[MODE],"exit":rc,"start_utc":started,"end_utc":datetime.now(timezone.utc).isoformat(),"lock_unchanged":before==hashlib.sha256(Path("Cargo.lock").read_bytes()).hexdigest()}
    if MODE in ("agent-tests","workspace-tests"):
        assert os.environ.get("TAUMINUS_WINDOWS_AGENTS")=="1"
        result=(EVIDENCE/(MODE+".log")).read_text(encoding="utf8")
        data["agents"]={name:"test "+name+" ... ok" in result for name in ["the_openssh_agent_service_signs_the_login","pageant_signs_the_login"]}
    write(MODE,data)
    print("RESULT",json.dumps(data),flush=True)
    if rc or not data["lock_unchanged"] or not all(data.get("agents",{}).values()): sys.exit(1)
