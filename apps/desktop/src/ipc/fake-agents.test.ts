// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, expect, it } from "vitest";

import { type AgentRowView, type AgentStartView, agentKeyId, applyAgentEvent } from "./agents.ts";
import { FakeAgents, HOOKS_TRACKED, MAX_ATTACHED, NOTHING_TRACKED } from "./fake-agents.ts";

const request: AgentStartView = {
  hostId: "web",
  cli: "claude-code",
  args: [],
  projectId: "shop",
  folder: "/srv/shop",
  executable: null,
};

let agents: FakeAgents;
let rows: Map<string, AgentRowView>;

beforeEach(async () => {
  agents = new FakeAgents();
  rows = new Map();
  await agents.list((event) => {
    rows = applyAgentEvent(rows, event);
  });
});

it("keeps two sessions of one agent in one project as two rows", async () => {
  agents.trackHooks("web");
  const first = await agents.start(request);
  const second = await agents.start(request);
  expect(first).not.toEqual(second);
  expect(rows.size).toBe(2);
  expect([...rows.values()].map((row) => row.activity)).toEqual(["starting", "starting"]);
});

it("marks a host's rows stale on a lost link and removes none", async () => {
  const web = await agents.start(request);
  const db = await agents.start({ ...request, hostId: "db" });
  agents.loseLink("web");
  expect(rows.size).toBe(2);
  const stale = Object.fromEntries([...rows.values()].map((row) => [row.key.hostId, row.stale]));
  expect(stale).toEqual({ web: true, db: false });
  agents.report(web, { activity: "idle" });
  agents.detach(db);
  expect(rows.size).toBe(2);
  expect([...rows.values()].map((row) => row.stale)).toEqual([false, true]);
});

it("lists a session as Unknown where nothing reports status, and says so", async () => {
  await agents.start(request);
  const [row] = rows.values();
  expect(row?.activity).toBe("unknown");
  expect(row?.tracked).toBe(NOTHING_TRACKED);
  agents.trackHooks("web");
  expect([...rows.values()][0]?.tracked).toBe(HOOKS_TRACKED);
});

it("refuses the 65th attached stream with the cap while detached rows are unlimited", async () => {
  const keys = await Promise.all(
    Array.from({ length: MAX_ATTACHED + 10 }, () => agents.start(request)),
  );
  for (const key of keys.slice(0, MAX_ATTACHED)) agents.attach(key);
  const next = keys[MAX_ATTACHED];
  if (!next) throw new Error("a key past the cap");
  expect(() => {
    agents.attach(next);
  }).toThrow(expect.objectContaining({ code: "limit_reached" }));
  expect(rows.size).toBe(MAX_ATTACHED + 10);
});

it("sends nothing more to a listener that stopped", async () => {
  let events = 0;
  const stop = await agents.list(() => {
    events += 1;
  });
  await agents.start(request);
  stop();
  await agents.start(request);
  expect(events).toBe(2);
  expect(rows.size).toBe(2);
});

it("resumes only a session with a conversation, in a new row", async () => {
  const key = await agents.start(request);
  await expect(agents.resume(key)).rejects.toMatchObject({ code: "not_allowed" });
  agents.report(key, { conversation: "c0ffee" });
  const resumed = await agents.resume(key);
  expect(rows.size).toBe(2);
  expect([...rows.values()].find((row) => row.key.runtimeId === resumed.runtimeId)).toMatchObject({
    conversation: "c0ffee",
    projectId: "shop",
  });
});

it.each([
  ["hook", "allowed"],
  ["osc7501", "allowed"],
  ["screen", "skipped"],
  ["weak", "skipped"],
  ["process", "skipped"],
  [null, "skipped"],
] as const)("matches the Rust user-send decision for %s evidence", async (source, kind) => {
  const key = await agents.start(request);
  agents.bindSession(1, key);
  for (const activity of ["idle", "working"] as const) {
    agents.report(key, { activity, source });
    expect(agents.gateUserSend(1)).toEqual(
      kind === "allowed"
        ? { kind }
        : {
            kind,
            reason: "the agent's status is read from its screen only",
            confirmation: null,
            busy: false,
          },
    );
  }
});

// These are the unavailable states in Rust's an_explicit_send_only_accepts_current_hook_or_osc_status.
it.each([
  ["needsInput", "hook", true, "the agent is waiting for your input"],
  ["idle", "hook", true, "the agent's status may be out of date"],
  ["starting", null, false, "the agent has not confirmed it is ready"],
  ["unknown", null, false, "the agent's status is unknown"],
] as const)(
  "reports the Rust refusal for %s from %s with stale=%s",
  async (activity, source, stale, reason) => {
    const key = await agents.start(request);
    agents.bindSession(1, key);
    agents.report(key, { activity, source, stale });
    expect(agents.gateUserSend(1)).toEqual({
      kind: "skipped",
      reason,
      confirmation: null,
      busy: false,
    });
  },
);

it("tracks unread results independently for desktop and phone", async () => {
  const key = await agents.start(request);
  const row = () => rows.get(agentKeyId(key));
  expect(row()).toMatchObject({ resultSerial: "0", unseen: false, phoneUnseen: false });

  agents.report(key, { activity: "idle", result: "completed" });
  expect(row()).toMatchObject({ resultSerial: "1", unseen: true, phoneUnseen: true });

  await agents.seen(key, "phone", "1");
  agents.report(key, { activity: "idle", result: "completed" });
  expect(row()).toMatchObject({ resultSerial: "1", unseen: true, phoneUnseen: false });

  agents.report(key, { activity: "working", result: null });
  expect(row()).toMatchObject({ resultSerial: "1", unseen: false, phoneUnseen: false });

  agents.report(key, { activity: "idle", result: "failed" });
  await agents.seen(key, "desktop", "1");
  expect(row()).toMatchObject({ resultSerial: "2", unseen: true, phoneUnseen: true });
  await agents.seen(key, "desktop", "2");
  expect(row()).toMatchObject({ resultSerial: "2", unseen: false, phoneUnseen: true });

  agents.report(key, { activity: "idle", result: "cancelled" });
  expect(row()).toMatchObject({ resultSerial: "3", unseen: false, phoneUnseen: false });
});
