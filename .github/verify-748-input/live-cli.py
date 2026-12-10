"""Replay the candidate's witnessed note bytes through the pinned Linux Claude editor."""
import base64, fcntl, hashlib, http.server, json, os, pathlib, pty, select, shlex, signal, struct, subprocess, sys, tarfile, tempfile, termios, threading, time, urllib.request, uuid

suggestion_probe = "--suggestion" in sys.argv
evidence = pathlib.Path(__file__).resolve().parent
scratch = pathlib.Path(tempfile.mkdtemp(prefix="pr748-real-cli-"))
binary = scratch / "claude"
archive = scratch / "release.tgz"
url = "https://registry.npmjs.org/@anthropic-ai/claude-code-linux-x64/-/claude-code-linux-x64-2.1.286.tgz"
digest = hashlib.sha512()
with urllib.request.urlopen(url, timeout=45) as source, archive.open("wb") as out:
    while chunk := source.read(1024*1024):
        out.write(chunk)
        digest.update(chunk)
assert base64.b64encode(digest.digest()).decode() == "PnVL8ZCEev3IexLeOc9/QRfqRDUZRgnsaMLdpjlBN0VaieeTrf7mZ2JJi29ue2KAqHvq6SsOadU5G/shnFE4MA=="
with tarfile.open(archive, "r:gz") as bundle:
    member, = [m for m in bundle if m.isfile() and pathlib.PurePosixPath(m.name).name == "claude"]
    with bundle.extractfile(member) as f, binary.open("wb") as out:
        import shutil
        shutil.copyfileobj(f, out)
binary.chmod(0o700)
folder = scratch / "project"
cfg = scratch / "config"
folder.mkdir()
cfg.mkdir()
sid = str(uuid.uuid4())
events = scratch / "hooks.jsonl"
hook = scratch / "record.py"
hook.write_text("import json,sys\nr=json.load(sys.stdin)\nwith open(sys.argv[1],'a') as f: print(json.dumps({k:r.get(k) for k in ('hook_event_name','session_id','prompt','transcript_path','turn_id','prompt_id')}),file=f)\n")
hook_cmd = shlex.join(["/usr/bin/python3", str(hook), str(events)])
settings = scratch / "settings.json"
settings.write_text(json.dumps({"promptSuggestionEnabled":suggestion_probe,"hooks":{k:[{"hooks":[{"type":"command","command":hook_cmd}]}] for k in ["SessionStart","UserPromptSubmit","Stop"]}}))
for path in (cfg/".claude.json", scratch/".claude.json"):
    path.write_text(json.dumps({"hasCompletedOnboarding":True,"lastOnboardingVersion":"2.1.286","theme":"dark","promptSuggestionEnabled":suggestion_probe,"projects":{str(folder):{"hasTrustDialogAccepted":True}},"customApiKeyResponses":{"approved":["offline-fixture-credential"[-20:]],"rejected":[]}}))
hold_turn = threading.Event()
response_pending = threading.Event()
release_turn = threading.Event()
suggestion_requested = threading.Event()
suggestion = "Inspect the cobalt fixture"
class Receiver(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        request=json.loads(self.rfile.read(int(self.headers.get("Content-Length",0))))
        is_suggestion = "suggestion mode" in json.dumps(request).lower()
        answer = suggestion if is_suggestion else "fixture response"
        if is_suggestion: suggestion_requested.set()
        if hold_turn.is_set() and self.path.split("?")[0].endswith("/messages") and "ordinary pending turn" in json.dumps(request.get("messages",[])):
            response_pending.set()
            if not release_turn.wait(timeout=20): return
        msg={"id":"msg_"+uuid.uuid4().hex,"type":"message","role":"assistant","model":"fixture","content":[],"stop_reason":None,"stop_sequence":None,"usage":{"input_tokens":4,"output_tokens":0}}
        if not request.get("stream",False):
            msg.update(content=[{"type":"text","text":answer}],stop_reason="end_turn")
            body=json.dumps(msg).encode()
            self.send_response(200)
            self.send_header("Content-Type","application/json")
            self.send_header("Content-Length",str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        packets=[{"type":"message_start","message":msg},{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}},{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":answer}},{"type":"content_block_stop","index":0},{"type":"message_delta","delta":{"stop_reason":"end_turn","stop_sequence":None},"usage":{"output_tokens":2}},{"type":"message_stop"}]
        body="".join("event: "+p["type"]+"\ndata: "+json.dumps(p)+"\n\n" for p in packets).encode()
        self.send_response(200)
        self.send_header("Content-Type","text/event-stream")
        self.send_header("Content-Length",str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self,*args): pass
server=http.server.ThreadingHTTPServer(("127.0.0.1",0),Receiver)
threading.Thread(target=server.serve_forever,daemon=True).start()
env=dict(HOME=str(scratch),USER=os.environ["USER"],PATH="/usr/bin:/bin",TERM="xterm-256color",LANG="C.UTF-8",CLAUDE_CONFIG_DIR=str(cfg),DISABLE_AUTOUPDATER="1",DISABLE_TELEMETRY="1",CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",ANTHROPIC_API_KEY="offline-fixture-credential",ANTHROPIC_BASE_URL="http://127.0.0.1:"+str(server.server_port),XDG_CONFIG_HOME=str(scratch/"xdg"),TMPDIR=str(scratch/"tmp"))
env["CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION"]="true" if suggestion_probe else "false"
env["DISABLE_ERROR_REPORTING"]="1"
env["DISABLE_NON_ESSENTIAL_MODEL_CALLS"]="0" if suggestion_probe else "1"
if suggestion_probe:
    env.pop("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",None)
(scratch/"tmp").mkdir()
version=subprocess.check_output([str(binary),"--version"],cwd=folder,env=env,text=True,timeout=20).strip()
assert "2.1.286" in version
print("Published CLI",version,"fixture",scratch,flush=True)
pid,fd=pty.fork()
if pid==0:
    os.chdir(folder)
    os.execve(binary,[str(binary),"--permission-mode","default","--strict-mcp-config","--tools","","--session-id",sid,"--settings",str(settings)],env)
fcntl.ioctl(fd,termios.TIOCSWINSZ,struct.pack("HHHH",38,120,0,0))
screen=bytearray()
def drain():
    try:
        while chunk:=os.read(fd,65536):
            screen.extend(chunk)
            if len(screen)>131072: del screen[:-65536]
            if b"\x1b[6n" in chunk: os.write(fd,b"\x1b[1;1R")
    except OSError: pass
threading.Thread(target=drain,daemon=True).start()
def rows():
    return [json.loads(l) for l in events.read_text().splitlines() if l] if events.exists() else []
def wire(data):
    if isinstance(data,str):data=data.encode()
    while data:
        size=os.write(fd,data); data=data[size:]
    time.sleep(.12)
def stopped(before,expected):
    until=time.monotonic()+25
    while time.monotonic()<until:
        new=rows()[before:]
        stops=[r for r in new if r["hook_event_name"]=="Stop"]
        if stops:
            prompts=[r["prompt"] for r in new if r["hook_event_name"]=="UserPromptSubmit"]
            if prompts!=[expected]:raise AssertionError(("wrong submitted prompt",list(map(len,prompts)),len(expected),[(p[-120:]) for p in prompts], expected[-120:]))
            assert len(stops)==1 and stops[0]["session_id"]==sid
            path=pathlib.Path(stops[0]["transcript_path"])
            while time.monotonic()<until:
                try:
                    users=[json.loads(l) for l in path.read_text().splitlines() if l]
                except (FileNotFoundError,ValueError):
                    time.sleep(.05)
                    continue
                users=[r for r in users if r.get("type")=="user"]
                # Check the ordinal as well as the text: later notes repeat.
                turn_count=sum(r["hook_event_name"]=="UserPromptSubmit" for r in rows())
                if len(users)==turn_count and users[-1].get("message",{}).get("content")==expected:
                    break
                time.sleep(.05)
            else:
                raise AssertionError(("transcript did not persist this submission",len(expected),expected[-80:]))
            matches=[users[-1]]
            assert len([r for r in rows()[before:] if r["hook_event_name"]=="Stop"])==1
            time.sleep(.25)
            return dict(prompt=expected,stop=stops[0],user_uuid=matches[-1].get("uuid"))
        time.sleep(.1)
    raise RuntimeError(("timed out waiting for Stop",rows()[-3:],bytes(screen[-1500:]).decode(errors="replace")))
def observations(case):
    saved = json.loads((evidence/"witnesses.json").read_text())[case]
    stop, after = saved["stop"], saved["after"]
    assert stop["case"] == after["case"] == case
    return stop, after, json.loads(stop["stops"].strip())

result={"version":version,"pid":pid,"session_id":sid,"candidate":json.loads((evidence/"candidate.json").read_text())["candidate"],"cases":{}}
stem="live-suggestion" if suggestion_probe else "live-cli"
def save():
    (evidence/(stem+"-result.json")).write_text(json.dumps(result,ensure_ascii=False,indent=2))
def turn_events(before):
    return [r for r in rows()[before:] if r["hook_event_name"] in ("UserPromptSubmit","Stop")]
def quiet(before):
    time.sleep(.6)
    assert not turn_events(before),turn_events(before)
def frame_body(frame):
    assert frame.startswith("\x1b[200~") and frame.endswith("\x1b[201~")
    assert frame.count("\x1b[200~")==frame.count("\x1b[201~")==1
    return frame[6:-6]
def run_suggestion():
    n=len(rows())
    wire("Please review the example fixture and then suggest a next step.");wire("\r")
    stopped(n,"Please review the example fixture and then suggest a next step.")
    result["provider_requested_suggestion"]=suggestion_requested.wait(12)
    until=time.monotonic()+6
    while suggestion.encode() not in bytes(screen) and time.monotonic()<until: time.sleep(.1)
    shown=suggestion.encode() in bytes(screen)
    result["verified_suggestion_visible"]=shown
    if shown and result["provider_requested_suggestion"]:
        n=len(rows());wire("\r")
        until=time.monotonic()+3
        while not turn_events(n) and time.monotonic()<until:time.sleep(.05)
        result["suggestion_enter_events"]=turn_events(n)
        if turn_events(n): result["suggestion_turn"]=stopped(n,suggestion)
        else:
            wire("\r")
            result["suggestion_second_enter"]=stopped(n,suggestion)
    save()
    assert shown and result["provider_requested_suggestion"], "No visible provider-backed suggestion was observed"
def run_controls():
    n=len(rows());wire("raw witness ready");wire("\r");stopped(n,"raw witness ready")
    for case in ("idle-empty-enter","escaped-enter-ctrl-e"):
        stop,after,expected=observations(case)
        n=len(rows())
        if case=="escaped-enter-ctrl-e":
            wire("first line");wire("\\");wire("\x05")
        wire("\r");quiet(n)
        frame_body(stop["wire"])
        wire(stop["wire"]);quiet(n)
        if case=="escaped-enter-ctrl-e": wire("second line")
        wire("\r")
        first=stopped(n,expected)
        next_frame=after["wire"][len(stop["wire"]):]
        next_prompt=frame_body(next_frame)
        n=len(rows());wire(next_frame);wire("\r");following=stopped(n,next_prompt)
        result["cases"][case]=dict(prior=first,after=following,tauminus_consumed=stop["consumed"],tauminus_following_consumed=after["consumed"])
        save();print(case,"exact prompt, one Stop, and following note confirmed",flush=True)
    hold_turn.set()
    n=len(rows());wire("ordinary pending turn");wire("\r")
    try:
        assert response_pending.wait(10),"fixture provider did not receive ordinary turn"
        pending=turn_events(n)
        assert [(r["hook_event_name"],r["prompt"]) for r in pending]==[("UserPromptSubmit","ordinary pending turn")],pending
        wire("\r");time.sleep(.5)
        assert turn_events(n)==pending,turn_events(n)
    finally:
        hold_turn.clear();release_turn.set()
    result["ordinary_pending"]=stopped(n,"ordinary pending turn")
    save()
    n=len(rows())
    wire("\ufeff");wire("\r")
    until=time.monotonic()+2
    while not turn_events(n) and time.monotonic()<until:time.sleep(.05)
    submitted=[r["prompt"] for r in turn_events(n) if r["hook_event_name"]=="UserPromptSubmit"]
    result["feff"]={"events_after_enter":turn_events(n)}
    if submitted:
        assert len(submitted)==1 and submitted[0] in ("\ufeff",""),submitted
        result["feff"]["turn"]=stopped(n,submitted[0])
    else:
        wire("FEFF control");wire("\r")
        until=time.monotonic()+10
        while not turn_events(n) and time.monotonic()<until:time.sleep(.05)
        prompts=[r["prompt"] for r in turn_events(n) if r["hook_event_name"]=="UserPromptSubmit"]
        assert len(prompts)==1 and prompts[0] in ("FEFF control","\ufeffFEFF control"),prompts
        result["feff"]["following"]=stopped(n,prompts[0])
    save()
try:
    deadline=time.monotonic()+18
    while not any(r["hook_event_name"]=="SessionStart" for r in rows()) and time.monotonic()<deadline: time.sleep(.1)
    assert any(r["hook_event_name"]=="SessionStart" for r in rows())
    time.sleep(.7)
    result["exe"]=os.readlink(f"/proc/{pid}/exe")
    if suggestion_probe: run_suggestion()
    else: run_controls()
finally:
    (evidence/(stem+"-screen-tail.bin")).write_bytes(screen[-4096:])
    try:os.killpg(pid,signal.SIGTERM)
    except ProcessLookupError:pass
    for _ in range(30):
        if os.waitpid(pid,os.WNOHANG)[0]:break
        time.sleep(.1)
    else:
        os.killpg(pid,signal.SIGKILL);os.waitpid(pid,0)
    os.close(fd);server.shutdown();server.server_close()
