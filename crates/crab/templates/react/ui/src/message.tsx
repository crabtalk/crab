import type { App } from "@modelcontextprotocol/ext-apps";
import { useApp, useHostStyles } from "@modelcontextprotocol/ext-apps/react";
import { StrictMode, useState } from "react";
import { createRoot } from "react-dom/client";
import type { Tools } from "../crab.d.ts";
import "./message.css";

type Saved = Tools["recall"]["result"];
type CallToolResult = Awaited<ReturnType<App["callServerTool"]>>;

function Message() {
  // The last result shown: the call that opened this page, then each refresh.
  const [result, setResult] = useState<CallToolResult | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [saving, setSaving] = useState(false);
  const { app, error } = useApp({
    appInfo: { name: "__NAME__", version: "0.1.0" },
    capabilities: {},
    onAppCreated: (app) => {
      app.ontoolresult = (opened) => setResult(opened);
      app.onerror = console.error;
    },
  });
  useHostStyles(app, app?.getHostContext());

  async function save() {
    if (!app || !draft) return;
    const args: Tools["remember"]["arguments"] = { message: draft };
    setSaving(true);
    setFailure(null);
    try {
      const remembered = await app.callServerTool({ name: "remember", arguments: args });
      if (remembered.isError) {
        setResult(remembered);
        return;
      }
      setDraft("");
      setResult(await app.callServerTool({ name: "recall", arguments: {} }));
    } catch (caught) {
      setFailure(String(caught));
    } finally {
      setSaving(false);
    }
  }

  return (
    <main>
      <Shown result={result} failure={failure ?? error?.message ?? null} />
      {/* A host's sandbox may omit `allow-forms`, which stops a form submitting. */}
      <div className="compose">
        <input
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
          placeholder="A new message"
        />
        <button onClick={save} disabled={!app || saving}>
          Save
        </button>
      </div>
    </main>
  );
}

function Shown({ result, failure }: { result: CallToolResult | null; failure: string | null }) {
  if (failure) {
    return <p className="error">{failure}</p>;
  }
  if (!result) {
    return <p className="empty">Loading…</p>;
  }
  if (result.isError) {
    const block = result.content.find((block) => block.type === "text");
    return <p className="error">{block?.type === "text" ? block.text : "The call failed."}</p>;
  }
  const { message } = result.structuredContent as Saved;
  return message == null ? <p className="empty">Nothing saved yet.</p> : <p>{message}</p>;
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Message />
  </StrictMode>,
);
