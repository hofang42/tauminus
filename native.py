import sys,os,subprocess,pathlib
art=pathlib.Path(__file__).resolve().parent
s=(art/"wire.py").read_text()
s=s[:s.index("tui_dir=pathlib.Path")]
s=s.replace('assert self.path.endswith("/chat/completions")',"""assert self.path.endswith("/chat/completions")
        if requests[-1]["sentinel"]:
            (run/"provider-hold").touch()
            limit=time.monotonic()+45
            while not (run/"provider-hold.release").exists():
                if time.monotonic()>limit: raise TimeoutError("late reply not released")
                time.sleep(.02)""")
exec(s)
native=(evidence/"native-exe.txt").read_text().strip()
env.update({k:os.environ[k] for k in ("DISPLAY","XAUTHORITY") if k in os.environ})
env.update({"TAUMINUS_RECEIVER_HOLD":str(run/"provider-hold"),"TAUMINUS_FIXTURE_CONFIG":json.dumps(config),"TAUMINUS_OPENCODE_BIN":str(bin),"RUST_BACKTRACE":"1"})
name="agents::chat::tests::opencode::native_opencode_live_send_survives_raw_resume"
r=subprocess.run([native,"--ignored","--exact",name,"--nocapture"],env=env,cwd=project,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=180)
(evidence/"native-test.log").write_bytes(r.stdout)
print(r.stdout.decode()[-2600:],flush=True)
assert r.returncode==0 and b"1 passed" in r.stdout
assert len([p for p in requests if p["sentinel"]])==1

(evidence/"native-receipt.json").write_text(json.dumps({"head":"452e018b6e8cb14f32a5f152c7b065342b7b3da5","opencode":version,"provider":requests,"submittedOnce":True,"result":"native Raw to Chat and back, held reply and restored history passed"},indent=2))
