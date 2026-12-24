import type { HLJSApi, LanguageFn } from "highlight.js";

// highlight.js core + a few languages, loaded on the first code block so idle RAM stays small.
const loaders: Record<string, () => Promise<{ default: LanguageFn }>> = {
  python: () => import("highlight.js/lib/languages/python"),
  javascript: () => import("highlight.js/lib/languages/javascript"),
  typescript: () => import("highlight.js/lib/languages/typescript"),
  java: () => import("highlight.js/lib/languages/java"),
  cpp: () => import("highlight.js/lib/languages/cpp"),
  go: () => import("highlight.js/lib/languages/go"),
  rust: () => import("highlight.js/lib/languages/rust"),
  sql: () => import("highlight.js/lib/languages/sql"),
  bash: () => import("highlight.js/lib/languages/bash"),
  csharp: () => import("highlight.js/lib/languages/csharp"),
  c: () => import("highlight.js/lib/languages/c"),
  kotlin: () => import("highlight.js/lib/languages/kotlin"),
  swift: () => import("highlight.js/lib/languages/swift"),
  json: () => import("highlight.js/lib/languages/json"),
  yaml: () => import("highlight.js/lib/languages/yaml"),
  xml: () => import("highlight.js/lib/languages/xml"),
  powershell: () => import("highlight.js/lib/languages/powershell"),
};

const aliases: Record<string, string> = { py: "python", js: "javascript", ts: "typescript", "c++": "cpp", sh: "bash" ,"c#": "csharp",
  cs: "csharp",
  tsx: "typescript",
  jsx: "javascript",
  golang: "go",
  shell: "bash",
  yml: "yaml",
  html: "xml",
  ps1: "powershell",};

let core: Promise<HLJSApi> | undefined;

/** Returns highlight.js output. highlight.js HTML-escapes the source text, so the result is safe to inject. */
export async function highlight(code: string, lang: string): Promise<string | null> {
  const name = aliases[lang.toLowerCase()] ?? lang.toLowerCase();
  const load = loaders[name];
  if (!load) return null; // unknown language: caller shows plain text
  core ??= import("highlight.js/lib/core").then((m) => m.default);
  const hljs = await core;
  if (!hljs.getLanguage(name)) hljs.registerLanguage(name, (await load()).default);
  return hljs.highlight(code, { language: name, ignoreIllegals: true }).value;
}
