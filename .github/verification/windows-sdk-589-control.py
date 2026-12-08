from pathlib import Path
import json,subprocess,re
groups=json.loads(Path(__file__).with_suffix(".json").read_text())
sha=subprocess.check_output(["git","rev-parse","HEAD"],text=True).strip()
assert sha=='b0972e4e07866dbcac594fd5b1e0b0a1b7fb605e'
e=Path("verification-589-control");e.mkdir()
Path("apps/desktop/dist").mkdir(parents=True,exist_ok=True)
results={}
for group,names in groups.items():
    args=["cargo","test","--locked","-j1","-p",*group.split(),"--",*names,"--exact","--test-threads=1"]
    log=e/(group.split()[0]+".log")
    with log.open("w",encoding="utf8") as f:
        p=subprocess.Popen(args,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True,encoding="utf8",errors="replace")
        for line in p.stdout:
            f.write(line);print(line,end="",flush=True)
        rc=p.wait()
    text=log.read_text(encoding="utf8")
    failed=set(re.findall(r"^---- (.+?) stdout ----$",text,re.M))
    totals=re.findall(r"test result: (?:ok|FAILED)[.] ([0-9]+) passed; ([0-9]+) failed;",text)
    assert len(totals)==1 and sum(map(int,totals[0]))==len(names),(group,totals)
    assert len(failed)==int(totals[0][1]) and bool(rc)==bool(failed)
    results[group]={"exit":rc,"failed":sorted(failed),"passed":[name for name in names if name not in failed]}
    (e/"results.json").write_text(json.dumps({"control":sha,"groups":results},indent=2),encoding="utf8")
