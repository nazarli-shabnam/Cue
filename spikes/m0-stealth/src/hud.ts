import { invoke } from "@tauri-apps/api/core";

const out = document.getElementById("out") as HTMLPreElement;
const log = (v: unknown) => (out.textContent = typeof v === "string" ? v : JSON.stringify(v, null, 1));

const commands: Record<string, () => Promise<unknown>> = {
  show_canvas: () => invoke("show_canvas_cmd"),
  hide_canvas: () => invoke("hide_canvas_cmd"),
  ring_center: () => invoke("ring_center_cmd"),
  prot_on: () => invoke("set_protection_cmd", { on: true }),
  prot_off: () => invoke("set_protection_cmd", { on: false }),
  reassert: () => invoke("reassert_cmd"),
  info: () => invoke("info_cmd"),
};

document.querySelectorAll<HTMLButtonElement>("button[data-cmd]").forEach((b) =>
  b.addEventListener("click", async () => {
    try {
      log((await commands[b.dataset.cmd!]()) ?? "ok");
    } catch (e) {
      log(`ERR ${e}`);
    }
  }),
);
