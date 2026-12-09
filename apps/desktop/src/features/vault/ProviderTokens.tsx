// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, useState } from "react";
import { messageOf } from "@/features/hosts/hosts-store.ts";
import type { VaultStore } from "./vault-store.ts";

const PROVIDERS = [
  ["github", "GitHub"],
  ["linear", "Linear"],
  ["claude-code", "Claude Code"],
  ["codex", "Codex"],
  ["opencode", "OpenCode"],
  ["gemini-cli", "Gemini CLI"],
] as const;

export function ProviderTokens({ store }: { store: VaultStore }) {
  const [provider, setProvider] = useState("github");
  return (
    <section aria-label="Service tokens">
      <label>
        Provider{" "}
        <select className="tm-input" value={provider} onChange={(e) => setProvider(e.target.value)}>
          {PROVIDERS.map(([id, name]) => (
            <option key={id} value={id}>
              {name}
            </option>
          ))}
        </select>
      </label>
      <TokenEditor key={provider} store={store} provider={provider} />
    </section>
  );
}

function TokenEditor({ store, provider }: { store: VaultStore; provider: string }) {
  const [present, setPresent] = useState<boolean>();
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => {
    let current = true;
    void store.providerTokenPresent(provider).then(
      (value) => {
        if (current) setPresent(value);
      },
      (cause: unknown) => {
        if (current) setError(messageOf(cause));
      },
    );
    return () => {
      current = false;
    };
  }, [store, provider]);

  const save = async (remove: boolean) => {
    const input = field.current;
    if (!input || busy || present === undefined || (!remove && !input.value)) return;
    const value = remove ? null : input.value;
    input.value = "";
    setBusy(true);
    setError(undefined);
    try {
      await store.setProviderToken(provider, value);
      setPresent(!remove);
    } catch (cause) {
      setError(messageOf(cause));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        void save(false);
      }}
    >
      <p role="status">
        {present === undefined
          ? "Reading token status?"
          : present
            ? "Token stored on this device."
            : "No token stored."}
      </p>
      <label>
        New token{" "}
        <input
          className="tm-input"
          type="password"
          ref={field}
          autoComplete="new-password"
          disabled={busy || present === undefined}
          required
        />
      </label>
      <button type="submit" className="tm-btn" disabled={busy || present === undefined}>
        Save token
      </button>
      {present && (
        <button type="button" className="tm-btn" disabled={busy} onClick={() => void save(true)}>
          Remove token
        </button>
      )}
      {error && <p role="alert">{error}</p>}
    </form>
  );
}
