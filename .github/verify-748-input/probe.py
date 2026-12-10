from pathlib import Path
import subprocess,json,itertools,os
d=Path(__file__).resolve().parent
src=Path.cwd()/"crates/tauminus-app/src/session/chat_input/raw_draft.rs"
deps=Path(os.environ["CARGO_TARGET_DIR"])/"debug"/"deps"
assert src.exists() and deps.exists()
sha=subprocess.check_output(["git","rev-parse","HEAD"],text=True).strip()
assert sha==json.loads((d/"candidate.json").read_text())["candidate"]
driver=d/"tracker_probe.rs"
driver.write_text('#[path = '+json.dumps(str(src))+'] mod raw_draft;\n'+r'''
fn main() {
    for (label, input) in [
        ("empty", "\r"),
        ("space", " \r"),
        ("feff", "\u{feff}\r"),
        ("accepted", "hello\r"),
        ("ctrl-e", "first\\\x05\r"),
        ("text-at-zero", "q\x1b[D\r"),
    ] {
        let mut draft=raw_draft::RawDraft::default();
        println!("{} {}", label, draft.keys(&mut vte::Parser::default(), input.as_bytes()));
    }
}
''')
names=["icu_properties","tauminus_domain","unicode_segmentation","vte"]
libs=[sorted(deps.glob("lib"+name+"-*.rlib"),key=lambda p:p.stat().st_mtime,reverse=True) for name in names]
assert all(libs)
args=["rustc","--edition=2024","-Awarnings","--crate-name","pr748_input_probe",str(driver),"-L","dependency="+str(deps),"-o",str(d/"tracker_probe")]
for i,options in enumerate(itertools.product(*libs)):
    if i>=8: raise RuntimeError("Could not identify compatible dependency artifacts")
    ex=[item for name,p in zip(names,options) for item in ("--extern",name+"="+str(p))]
    p=subprocess.run(args+ex,capture_output=True,text=True)
    if p.returncode==0: break
else: raise RuntimeError(p.stderr[-1600:])
data=subprocess.check_output([str(d/"tracker_probe")],text=True)
observed={line.split()[0]:int(line.split()[1]) for line in data.splitlines()}
assert [observed[k] for k in ("empty","space","accepted","ctrl-e","text-at-zero")]==[0,0,1,0,1],observed
(d/"tracker-probe.json").write_text(json.dumps({"sha":sha,"command":args+ex,"submissions":observed},indent=2))
print(sha,observed)
