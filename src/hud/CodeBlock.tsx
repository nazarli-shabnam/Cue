import { useEffect, useState } from "react";
import type { Code } from "../shared/events";
import { highlight } from "./highlight";

export function CodeBlock({ code }: { code: Code }) {
  const [html, setHtml] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    setHtml(null);
    highlight(code.text, code.lang).then((h) => alive && setHtml(h));
    return () => {
      alive = false;
    };
  }, [code.text, code.lang]);

  return (
    <div className="rounded-lg border border-white/10 bg-black/35">
      <div className="px-3 pt-1.5 text-[10px] uppercase tracking-wide text-white/40">{code.lang}</div>
      <pre className="m-0 whitespace-pre-wrap break-words px-3 pb-2.5 pt-1 font-mono text-[12px] leading-[1.45]">
        {html === null ? (
          code.text
        ) : (
          <code className="hljs" dangerouslySetInnerHTML={{ __html: html }} />
        )}
      </pre>
    </div>
  );
}
