// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import type { EditorView } from "@codemirror/view";

import { frameWindow, painted } from "./editor.tsx";

const pause = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

async function handshake(stage: "ready" | "complete", announce: () => void) {
  const eventName = "tm-trace-" + stage;
  await new Promise<void>((resolve, reject) => {
    const received = () => {
      clearTimeout(timer);
      delete document.documentElement.dataset["nativeEditorTrace"];
      resolve();
    };
    const timer = setTimeout(() => {
      window.removeEventListener(eventName, received);
      delete document.documentElement.dataset["nativeEditorTrace"];
      reject(new Error("No native trace acknowledgement for " + stage));
    }, 60_000);
    window.addEventListener(eventName, received, { once: true });
    document.documentElement.dataset["nativeEditorTrace"] = stage;
    announce();
  });
}

export async function traceEditor(
  view: EditorView,
  line: () => HTMLElement | null,
  neighbour: HTMLElement,
  announce: () => void,
) {
  const rect = neighbour.getBoundingClientRect();
  if (
    !neighbour.contains(
      document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2),
    )
  )
    throw new Error("The neighbouring terminal is not visible during tracing");
  if (!view.hasFocus || view.state.doc.lines !== 50_000 || line()?.textContent !== "line 1")
    throw new Error("The reopened editor does not have the focused benchmark fixture");
  await handshake("ready", announce);
  try {
    await frameWindow(async () => {
      for (let i = 0; i < 100; i++) {
        // oxlint-disable-next-line no-await-in-loop -- match each gated input's cadence
        await pause(37 + (i % 13));
        const expected = "x".repeat(i + 1) + "line 1";
        const matches = () =>
          view.state.doc.line(1).text === expected && line()?.textContent === expected;
        const mark = (phase: string) => performance.mark("native224/" + i + "/" + phase);
        mark("input");
        if (!document.execCommand("insertText", false, "x"))
          throw new Error("Native trace input failed");
        mark(matches() ? "return-match" : "return-pending");
        requestAnimationFrame(() => mark(matches() ? "raf-match" : "raf-pending"));
        let seen = false;
        // oxlint-disable-next-line no-await-in-loop -- the receiver must show the expected text twice
        await painted(() => {
          const ready = matches();
          if (ready && !seen) {
            seen = true;
            mark("expected");
          }
          return ready;
        });
        mark("after");
      }
    });
  } finally {
    // Let presentation feedback arrive for the last frame before flushing the stream.
    await pause(250);
    await handshake("complete", () => console.warn("native224 capture complete"));
  }
}
