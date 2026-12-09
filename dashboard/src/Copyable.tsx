import { useRef, useState } from "react";

// A block of text to copy, with a button beside it. Where the browser refuses the clipboard the
// text is selected, so that it can be copied by hand.
export function Copyable({ label, text }: { readonly label: string; readonly text: string }) {
  const block = useRef<HTMLPreElement>(null);
  const [state, setState] = useState<"idle" | "copied" | "manual">("idle");

  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
      setState("copied");
      setTimeout(() => setState("idle"), 2000);
    } catch {
      const node = block.current;
      if (node !== null) {
        const range = document.createRange();
        range.selectNodeContents(node);
        const selection = window.getSelection();
        selection?.removeAllRanges();
        selection?.addRange(range);
      }
      setState("manual");
    }
  }

  return (
    <div className="copyable">
      <pre ref={block} aria-label={label}>
        {text}
      </pre>
      <button type="button" onClick={() => void copy()} aria-label={`Copy ${label.toLowerCase()}`}>
        {state === "copied" ? "Copied" : "Copy"}
      </button>
      {state === "manual" && <span role="status">Your browser did not allow copying. The text is selected: copy it by hand.</span>}
    </div>
  );
}
