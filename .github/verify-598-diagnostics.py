from pathlib import Path
import collections,json,sys
expected=[["binding's name is too similar to existing binding","crates/tauminus-domain/src/guard.rs:2499:29"],["this argument is passed by value, but not consumed in the function body","crates/tauminus-domain/src/forward.rs:206:22"],["an inclusive range would be more readable","crates/tauminus-domain/src/guard.rs:2363:49"],["called `map(<f>).unwrap_or(<a>)` on an `Option` value","crates/tauminus-domain/src/guard.rs:2482:24"],["struct constructor field order is inconsistent with struct definition field order","crates/tauminus-domain/src/osc_status.rs:403:9"],["adding items after statements is confusing, since items exist from the start of the scope","crates/tauminus-domain/src/osc_status.rs:414:5"],["docs for function which may panic missing `# Panics` section","crates/tauminus-domain/src/snippet.rs:111:5"],["adding items after statements is confusing, since items exist from the start of the scope","crates/tauminus-domain/src/snippet.rs:126:9"],["adding items after statements is confusing, since items exist from the start of the scope","crates/tauminus-domain/src/snippet.rs:126:20"],["adding items after statements is confusing, since items exist from the start of the scope","crates/tauminus-domain/src/snippet.rs:126:33"],["more than 3 bools in a struct","crates/tauminus-domain/src/transfer.rs:224:1"],["these match arms have identical bodies","crates/tauminus-domain/src/transfer.rs:596:13"],["these match arms have identical bodies","crates/tauminus-domain/src/transfer.rs:597:13"]]
def messages(path):
    out=collections.Counter()
    for line in Path(path).read_text(errors="replace").splitlines():
        try: row=json.loads(line)
        except ValueError: continue
        if row.get("reason")!="compiler-message": continue
        msg=row["message"]
        if msg.get("level") not in ("warning","error"): continue
        for span in msg.get("spans",[]):
            if not span.get("is_primary"): continue
            if not span["file_name"].startswith(("crates/","apps/","xtask/")): continue
            anchor=(span["text"][0]["text"].strip() if span["text"] else "")
            k=(span["file_name"],(msg.get("code") or {}).get("code", ""),msg["message"],anchor)
            out[k]+=1
    return out
if sys.argv[1]=="base":
    lines=Path(sys.argv[2]).read_text(errors="replace").splitlines(); found=[]
    for i,line in enumerate(lines):
        if line.startswith("error: "):
            span=next((s.strip()[4:] for s in lines[i+1:i+6] if s.strip().startswith("--> ")),"")
            if span: found.append((line[7:],span))
    missing=collections.Counter(map(tuple,expected))-collections.Counter(found)
    print("Baseline exit",sys.argv[3],"matched candidate diagnostics",len(expected)-sum(missing.values()),"of",len(expected))
    for msg,span in found: print(span,msg)
    if sys.argv[3]!="101" or missing: raise SystemExit("Base does not establish all observed blocking diagnostics")
else:
    before=messages(sys.argv[2]); after=messages(sys.argv[3]); added=after-before
    print("Changed-crate baseline diagnostics",sum(before.values()),"candidate",sum(after.values()),"new",sum(added.values()))
    for k,n in added.items(): print(n,*k,sep=" | ")
    if added: raise SystemExit("Inspect newly observed diagnostics")
