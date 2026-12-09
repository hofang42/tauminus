import base64, hashlib, http.server, json, os, pathlib, pty, select, shutil, signal, socket, struct, subprocess, sys, tarfile, tempfile, threading, time, uuid
from contextlib import ExitStack
from fcntl import ioctl
from termios import TIOCSWINSZ

repo = pathlib.Path(__file__).resolve().parent / "product"
evidence = pathlib.Path(__file__).resolve().parent / "evidence"
run = pathlib.Path(tempfile.mkdtemp(prefix="t1fc-780-"))
print("profile", run, flush=True)
bin = run / "opencode"
archive = evidence / "linux.tgz"
with archive.open("rb") as file:
    assert base64.b64encode(hashlib.file_digest(file, "sha512").digest()).decode() == "SUQS023u46+2+wMUej1Cm8VSFpHUd2c6cO4m2r7suRaCgrdIjR1iXr7ebl31xb/gHzaYS65xnj1fxRqHpzhU1A=="
with tarfile.open(archive) as tf, bin.open("wb") as out:
    member = next(m for m in tf if m.isfile() and m.name.endswith("/opencode"))
    with tf.extractfile(member) as src: shutil.copyfileobj(src, out)
bin.chmod(0o700)
project = run / "project"
project.mkdir()
env = {"PATH":"/usr/bin:/bin","TERM":"xterm-256color","LANG":"C.UTF-8","HOME":str(run / "home"),
       "OPENCODE_TEST_HOME":str(run / "home"),"OPENCODE_DISABLE_AUTOUPDATE":"true",
       "OPENCODE_DISABLE_MODELS_FETCH":"true","OPENAI_API_KEY":"fixture",
       "HTTP_PROXY":"http://127.0.0.1:1","HTTPS_PROXY":"http://127.0.0.1:1","NO_PROXY":"127.0.0.1,localhost"}
for var in ["XDG_DATA_HOME","XDG_CACHE_HOME","XDG_CONFIG_HOME","XDG_STATE_HOME"]:
    env[var] = str(run/var)
for var in ["HOME","XDG_DATA_HOME","XDG_CACHE_HOME","XDG_CONFIG_HOME","XDG_STATE_HOME"]:
    pathlib.Path(env[var]).mkdir()
requests = []
ask = "Please acknowledge this local receiver test"
answer = "Reply from the loopback endpoint."
class Provider(http.server.BaseHTTPRequestHandler):
    def log_message(self,*args): pass
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        texts = [str(m.get("content")) for m in body.get("messages",[]) if m["role"]=="user"]
        requests.append({"path":self.path,"sentinel":any(ask in t for t in texts),"stream":body.get("stream")})
        print("model:", requests[-1], flush=True)
        assert self.path.endswith("/chat/completions")
        if body.get("stream"):
            self.send_response(200); self.send_header("Content-Type","text/event-stream"); self.end_headers()
            for delta, finish in [({"role":"assistant","content":answer[:10]},None),({"content":answer[10:]},None),({},"stop")]:
                chunk = {"id":"chatcmpl-fixture","created":1,"model":"fixture","object":"chat.completion.chunk","choices":[{"index":0,"delta":delta,"finish_reason":finish}]}
                self.wfile.write(("data: "+json.dumps(chunk)+"\n\n").encode()); self.wfile.flush()
            self.wfile.write(b"data: [DONE]\n\n")
        else:
            self.send_response(200); self.send_header("Content-Type","application/json"); self.end_headers()
            self.wfile.write(json.dumps({"id":"chatcmpl-fixture","model":"fixture","object":"chat.completion","choices":[{"index":0,"message":{"role":"assistant","content":answer},"finish_reason":"stop"}],"usage":{"prompt_tokens":2,"completion_tokens":2,"total_tokens":4}}).encode())
server=http.server.ThreadingHTTPServer(("127.0.0.1",0),Provider)
threading.Thread(target=server.serve_forever,daemon=True).start()
url = f"http://127.0.0.1:{server.server_port}/v1"
config={"provider":{"offline":{"npm":"@ai-sdk/openai-compatible","name":"Offline fixture","options":{"baseURL":url,"apiKey":"fixture"},"models":{"fixture":{"name":"Fixture"}}}},
        "enabled_providers":["offline"],"model":"offline/fixture","small_model":"offline/fixture","plugin":[],"mcp":{},"permission":"deny","share":"disabled"}
env["OPENCODE_CONFIG_CONTENT"]=json.dumps(config)
def command(*args):
    res=subprocess.run([bin,*args],cwd=project,env=env,timeout=30,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    if res.returncode: raise RuntimeError(f"command {args}: {res.stderr.decode()[-800:]}")
    return res.stdout.decode()
version=command("--version").strip()
assert version=="1.19.6", version
tui_dir=pathlib.Path(env["XDG_CONFIG_HOME"])/"opencode"
tui_dir.mkdir(exist_ok=True)
bridge=run/"bridge"; bridge.mkdir()
shutil.copyfile(repo/"apps/desktop/src-tauri/src/agents/chat/opencode-route.mjs",bridge/"route.mjs")
observer=tui_dir/"observe.mjs"
observer.write_text("""
import fs from 'node:fs';
export default {id:'test-ui-observer',tui(api) {
 setInterval(()=>{
  if(api.ui.dialog.open) api.ui.dialog.clear();
  const route=api.route.current, id=route.params?.sessionID;
  if (id && api.state.session.messages(id).at(-1)?.role==='assistant') {
   const message=api.state.session.messages(id).at(-1);
   const text=api.state.part(message.id).filter(p=>p.type==='text').map(p=>p.text).join('');
   fs.writeFileSync('observed.json', JSON.stringify({pid:process.pid,session:id,message:message.id,text,prompt:api.renderer.currentFocusedEditor?.plainText}));
  }
 },40);
}};""")
(tui_dir/"tui.json").write_text(json.dumps({"plugin":[observer.as_uri()]}))
(bridge/"tui.json").write_text(json.dumps({"plugin":[(bridge/"route.mjs").as_uri()]}))
env["OPENCODE_TUI_CONFIG"]=str(bridge/"tui.json")
seed=subprocess.run([bin,"run","--format","json","--model","offline/fixture","Seed the local saved conversation"], cwd=project,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=70)
print("seed:", seed.returncode,seed.stdout.decode()[-2200:],seed.stderr.decode()[-500:],flush=True)
assert seed.returncode==0
lines=[json.loads(s) for s in seed.stdout.splitlines() if s.startswith(b"{")]
session=next(v["sessionID"] for v in lines if v.get("type")=="text")
def observe(predicate):
    deadline=time.monotonic()+24
    while time.monotonic()<deadline:
        try:
            info=json.loads((project/"observed.json").read_text())
            if predicate(info): return info
        except (OSError,ValueError): pass
        time.sleep(.04)
    raise TimeoutError("waiting for observed TUI on "+str(project))
def launch_tui():
    master,slave=pty.openpty()
    ioctl(slave,TIOCSWINSZ,struct.pack("HHHH",24,80,0,0))
    proc=subprocess.Popen([bin,"--session",session],cwd=project,env=env,stdin=slave,stdout=slave,stderr=slave,start_new_session=True)
    os.close(slave)
    def drain():
        while True:
            try:
                if not os.read(master,65536): return
            except OSError: return
    threading.Thread(target=drain,daemon=True).start()
    return proc,master
def receipt(kind, expected=None, timeout=1.2):
    nonce=uuid.uuid4().hex; request=bridge/(kind+"-"+nonce); reply=bridge/("reply-"+nonce)
    tmp=bridge/("req-"+nonce); tmp.write_text(json.dumps(expected) if expected else ""); tmp.rename(request)
    deadline=time.monotonic()+timeout
    try:
        while time.monotonic()<deadline:
            try: return json.loads(reply.read_text())
            except (OSError,ValueError): time.sleep(.015)
        return None
    finally: request.unlink(missing_ok=True); reply.unlink(missing_ok=True)
def stop(p):
    if p.poll() is None: p.terminate()
    try: p.wait(timeout=3)
    except subprocess.TimeoutExpired: p.kill(); p.wait(timeout=4)
def wire(p, id, method, params):
    import selectors
    p.stdin.write((json.dumps({"jsonrpc":"2.0","id":id,"method":method,"params":params})+"\n").encode());p.stdin.flush()
    updates=[]; deadline=time.monotonic()+40
    while time.monotonic()<deadline:
        raready,_,_= select.select([p.stdout],[],[],max(.01,deadline-time.monotonic()))
        if not raready: break
        line=p.stdout.readline()
        if not line: raise RuntimeError("ACP exited "+method)
        obj=json.loads(line)
        if obj.get("method")=="session/update":
            up=obj["params"]["update"]
            if up.get("sessionUpdate") in ["agent_message_chunk","user_message_chunk"]: updates.append(up)
        elif obj.get("id")==id:
            assert "error" not in obj,obj
            return updates,obj["result"]
    raise TimeoutError("ACP "+method)
def history(p,id):
    vals,_=wire(p,id,"session/load",{"sessionId":session,"cwd":str(project),"mcpServers":[]})
    result={}
    for obj in vals:
        if obj["content"]["type"]=="text":
            mid=obj["messageId"]; result[mid]=result.get(mid,"")+obj["content"]["text"]
    return result
with ExitStack() as stack:
    def new_tui():
        p,fd=launch_tui();stack.callback(os.close,fd);stack.callback(stop,p);return p,fd
    tui,master=new_tui()
    initial=observe(lambda row:row["pid"]==tui.pid and row.get("prompt")=="" and row["text"]==answer)
    draft=b"Keep this unsent CLI draft"
    os.write(master,draft)
    observe(lambda row:row.get("prompt")==draft.decode())
    assert receipt("peek") is None
    assert observe(lambda row:row.get("prompt")==draft.decode())["pid"]==tui.pid
    os.write(master,b"\x7f"*len(draft))
    observe(lambda row:row.get("prompt")=="")
    active=receipt("hold")
    assert active and active["session"]==session and active["assistant"]==initial["message"]
    print("CLI draft and turn confirmed",flush=True)
    acp=subprocess.Popen([bin,"acp"],cwd=project,env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=(run/"acp-stderr.log").open("wb"),bufsize=0)
    stack.callback(stop,acp)
    _,init=wire(acp,1,"initialize",{"protocolVersion":1,"clientCapabilities":{}})
    assert init["agentCapabilities"]["loadSession"]
    original=history(acp,2)
    assert original[active["assistant"]]==answer
    stop(tui)
    live,done=wire(acp,3,"session/prompt",{"sessionId":session,"prompt":[{"type":"text","text":ask}]})
    raw=[(v.get("messageId"),v["content"].get("text")) for v in live if v["sessionUpdate"]=="agent_message_chunk" and v["content"]["type"]=="text"]
    print("ACP prompt",done,raw,flush=True)
    assert done["stopReason"]=="end_turn"
    replay=history(acp,4)
    print("reloaded",replay,flush=True)
    assert len(raw)>0 and "".join(v[1] for v in raw)==answer
    assert list(replay.values())[-2:]==[ask,answer]
    assert raw[-1][0]==list(replay)[-1],("live/saved message ID disagreement",raw,list(replay))
    assert sum(1 for t in replay.values() if t==ask)==1
    stop(acp)
    (project/"observed.json").unlink()
    resumed,fd=new_tui()
    screen=observe(lambda row:row.get("prompt")=="" and row["text"]==answer and row["message"]==list(replay)[-1])
    proof=receipt("restore",list(replay)[-1]); assert proof and proof["session"]==session and proof["assistant"]==screen["message"]
    assert screen["pid"]!=tui.pid
    assert not any(draft.decode() in t for t in replay.values())
    result={"head":"452e018b6e8cb14f32a5f152c7b065342b7b3da5","version":version,"platform":"Linux x86_64","scope":"real TUI route plugin and ACP protocol, outside Tauri IPC","session":session,"originalReply":active["assistant"],"returnedReply":proof["assistant"],"returnedText":screen["text"],"draftPreserved":True,"modelRequests":requests}
    (evidence/"wire-receipt.json").write_text(json.dumps(result,indent=2))
    print(json.dumps(result),flush=True)
