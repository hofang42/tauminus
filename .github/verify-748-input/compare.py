import json
from pathlib import Path

root = Path(__file__).resolve().parent
def receipt(name):
    return json.loads((root / name).read_text())

tracker = receipt("tracker-probe.json")
live = receipt("live-cli-result.json")
suggestion = receipt("live-suggestion-result.json")
assert live["candidate"] == suggestion["candidate"] == tracker["sha"] == receipt("candidate.json")["candidate"]
hooks = live["feff"]["events_after_enter"]
feff_count = sum(event["hook_event_name"] == "UserPromptSubmit" for event in hooks)
assert {case for case in live["cases"]} == {"idle-empty-enter", "escaped-enter-ctrl-e"}
assert live["ordinary_pending"]["prompt"] == "ordinary pending turn"
assert suggestion["provider_requested_suggestion"] and suggestion["verified_suggestion_visible"]
suggestion_count = sum(event["hook_event_name"] == "UserPromptSubmit" for event in suggestion["suggestion_enter_events"])
observed = {"candidate": tracker["sha"], "tracker_feff": tracker["submissions"]["feff"], "cli_feff": feff_count,
            "tracker_empty": tracker["submissions"]["empty"], "visible_suggestion_first_enter": suggestion_count}
(root / "comparison.json").write_text(json.dumps(observed, indent=2))
print(observed, flush=True)
assert tracker["submissions"]["feff"] == feff_count, "FEFF submissions disagree with CLI hooks"
assert tracker["submissions"]["empty"] == suggestion_count, "Visible suggestion submits on the first empty Enter"
