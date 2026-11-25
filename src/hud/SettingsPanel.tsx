import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import type { LlmView } from "../shared/events";
import { act, IconButton, Icons } from "./Chrome";

type Msg = { ok: boolean; text: string } | null;

const field =
  "w-full rounded-lg border border-white/15 bg-black/30 px-3 py-2 text-[13px] text-white outline-none placeholder:text-white/35 focus:border-indigo-300/60 disabled:opacity-50";
const button =
  "rounded-lg bg-white/10 px-3 py-1.5 text-[12px] font-medium text-white/90 hover:bg-white/20 disabled:opacity-40";

/** Provider + API key. Picking a provider is enough: the address and a default model come from Rust. */
export function SettingsPanel({ companion }: { companion: boolean }) {
  const [v, setV] = useState<LlmView | null>(null);
  const [provider, setProvider] = useState("");
  const [model, setModel] = useState("");
  const [baseUrl, setBaseUrl] = useState("");
  const [key, setKey] = useState("");
  const [advanced, setAdvanced] = useState(false);
  const [msg, setMsg] = useState<Msg>(null);
  const [busy, setBusy] = useState(false);
  const [pickerOpen, setPickerOpen] = useState(false);
  const keyBox = useRef<HTMLInputElement>(null);

  /** Refresh what Rust knows (key stored? defaults). Form fields are only filled on first load so a slow save cannot undo a newer choice. */
  const load = async (fillForm = false) => {
    const r = await invoke<LlmView>("llm_get");
    setV(r);
    if (fillForm) {
      setProvider(r.provider);
      setModel(r.model);
      setBaseUrl(r.provider === "custom" ? r.baseUrl : "");
    }
  };
  useEffect(() => {
    void load(true);
  }, []);
  useEffect(() => {
    if (v?.needsKey) keyBox.current?.focus();
  }, [v?.needsKey]);

  if (!v) return <div className="cue-in rounded-2xl border border-white/10 bg-[rgba(14,14,20,0.93)] p-4 text-[13px] text-white/50">Loading…</div>;

  const preset = v.presets.find((p) => p.id === provider);
  const needsKey = preset?.needsKey ?? true;
  const custom = provider === "custom";

  const save = async (): Promise<boolean> => {
    try {
      await invoke("llm_save", { provider, model: custom ? model : model === preset?.defaultModel ? "" : model, baseUrl });
      if (key.trim()) await invoke("key_save", { key });
      setKey("");
      await load();
      return true;
    } catch (e) {
      setMsg({ ok: false, text: String(e) });
      return false;
    }
  };

  const onProvider = (id: string) => {
    const p = v.presets.find((x) => x.id === id);
    setProvider(id);
    setModel(p?.defaultModel ?? "");
    setMsg(null);
    if (id !== "custom") void invoke("llm_save", { provider: id, model: "", baseUrl: "" }).then(() => load()).catch(() => {});
  };

  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    setMsg(null);
    try {
      await fn();
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className="cue-in flex max-h-[460px] flex-col gap-3 overflow-y-auto rounded-2xl border border-white/10 bg-[rgba(14,14,20,0.95)] p-4 no-scrollbar"
      onKeyDown={(e) => {
        if (e.key === "Escape") act("settings");
      }}
    >
      <div className="flex items-center">
        <span className="flex-1 text-[14px] font-semibold text-white/90">Settings</span>
        <IconButton label="Close settings" onClick={() => act("settings")}>
          {Icons.close}
        </IconButton>
      </div>

      <div className="flex flex-col gap-1 text-[12px] text-white/60">
        AI provider
        {/* A list drawn inside the panel, not a native <select>: a native dropdown opens in its own window, which
            would not be hidden from screen capture like the rest of the HUD. */}
        <button
          type="button"
          tabIndex={-1}
          aria-label="AI provider"
          aria-haspopup="listbox"
          aria-expanded={pickerOpen}
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => setPickerOpen((o) => !o)}
          className={`${field} flex items-center justify-between text-left`}
        >
          <span>{preset?.label ?? provider}</span>
          <span className="text-white/40">{pickerOpen ? "▴" : "▾"}</span>
        </button>
        {pickerOpen && (
          <div role="listbox" aria-label="Providers" className="flex flex-col overflow-hidden rounded-lg border border-white/15 bg-black/40">
            {v.presets.map((p) => (
              <button
                key={p.id}
                type="button"
                role="option"
                tabIndex={-1}
                aria-label={p.label}
                aria-selected={p.id === provider}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => {
                  setPickerOpen(false);
                  onProvider(p.id);
                }}
                className={`px-3 py-1.5 text-left text-[13px] hover:bg-white/10 ${p.id === provider ? "text-indigo-200" : "text-white/85"}`}
              >
                {p.label}
              </button>
            ))}
          </div>
        )}
      </div>

      <div className="flex items-center gap-3 text-[12px] text-white/60">
        <span className="flex-1">
          Cursor companion
          <span className="block text-[11px] text-white/40">A small guide beside your cursor that shows where to click. Hide or show the panel with Ctrl+Alt+Backspace.</span>
        </span>
        <button
          type="button"
          role="switch"
          aria-checked={companion}
          aria-label="Cursor companion"
          tabIndex={-1}
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => act("companion_toggle")}
          className={`relative h-5 w-9 shrink-0 rounded-full transition-colors ${companion ? "bg-indigo-400" : "bg-white/20"}`}
        >
          <span className={`absolute top-0.5 h-4 w-4 rounded-full bg-white transition-all ${companion ? "left-[18px]" : "left-0.5"}`} />
        </button>
      </div>

      <p className="m-0 text-[11px] leading-snug text-white/45">
        Walkthroughs send the front app's name and the labels of its buttons and menus to this provider. Never window titles, tab or file
        names, text fields, anything you typed, or screenshots. In web browsers only the app name is sent.
      </p>

      {needsKey ? (
        <label className="flex flex-col gap-1 text-[12px] text-white/60">
          API key
          <input
            ref={keyBox}
            aria-label="API key"
            type="password"
            autoComplete="off"
            spellCheck={false}
            className={field}
            placeholder={v.hasKey ? "A key is saved. Paste a new one to replace it" : "Paste your API key"}
            value={key}
            onChange={(e) => setKey(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void run(async () => void (await save() && setMsg({ ok: true, text: "Saved" })));
            }}
          />
        </label>
      ) : (
        <p className="text-[12px] text-white/60">No key needed. Make sure Ollama is running on this computer.</p>
      )}

      <div className="flex flex-wrap items-center gap-2">
        <button
          type="button"
          className={button}
          disabled={busy}
          onClick={() => run(async () => void ((await save()) && setMsg({ ok: true, text: "Saved" })))}
        >
          Save
        </button>
        <button
          type="button"
          className={button}
          disabled={busy}
          onClick={() =>
            run(async () => {
              if (!(await save())) return;
              try {
                setMsg({ ok: true, text: await invoke<string>("llm_test") });
              } catch (e) {
                setMsg({ ok: false, text: String(e) });
              }
            })
          }
        >
          Test
        </button>
        {v.hasKey && needsKey && (
          <button
            type="button"
            className={button}
            disabled={busy}
            onClick={() =>
              run(async () => {
                await invoke("key_remove");
                await load();
                setMsg({ ok: true, text: "Key removed" });
              })
            }
          >
            Remove key
          </button>
        )}
        {msg && <span className={`text-[12px] ${msg.ok ? "text-emerald-300" : "text-amber-300"}`}>{msg.text}</span>}
      </div>

      <button
        type="button"
        className="self-start text-[12px] text-white/45 hover:text-white/80"
        onClick={() => setAdvanced((a) => !a)}
      >
        {advanced || custom ? "▾" : "▸"} Advanced
      </button>
      {(advanced || custom) && (
        <div className="flex flex-col gap-2">
          <label className="flex flex-col gap-1 text-[12px] text-white/60">
            Model
            <input aria-label="Model" className={field} value={model} spellCheck={false} onChange={(e) => setModel(e.target.value)} />
          </label>
          <label className="flex flex-col gap-1 text-[12px] text-white/60">
            Service address
            <input
              aria-label="Service address"
              className={field}
              value={custom ? baseUrl : v.provider === provider ? v.baseUrl : ""}
              disabled={!custom}
              spellCheck={false}
              placeholder="https://…/v1"
              onChange={(e) => setBaseUrl(e.target.value)}
            />
          </label>
        </div>
      )}

      <p className="text-[11px] leading-snug text-white/40">
        Your key is kept in Windows Credential Manager. When you ask for an answer, your question and a few recent
        transcript lines go to the provider you chose. Audio never leaves this computer.
      </p>
    </div>
  );
}
