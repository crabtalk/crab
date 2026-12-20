import {
  App,
  applyDocumentTheme,
  applyHostFonts,
  applyHostStyleVariables,
  type McpUiHostContext,
} from "@modelcontextprotocol/ext-apps";
import type { Tools } from "../crab.d.ts";
import "./message.css";

type Saved = Tools["recall"]["result"];
type CallToolResult = Awaited<ReturnType<App["callServerTool"]>>;

const text = document.getElementById("message")!;
const input = document.querySelector("input")!;
const button = document.querySelector("button")!;

// A call's result: what the tool answered in `structuredContent`, or why it
// failed.
function show(result: CallToolResult) {
  if (result.isError) {
    const block = result.content.find((block) => block.type === "text");
    text.className = "error";
    text.textContent = block?.type === "text" ? block.text : "The call failed.";
    return;
  }
  const { message } = result.structuredContent as Saved;
  text.className = message == null ? "empty" : "";
  text.textContent = message ?? "Nothing saved yet.";
}

function applyHost(context: McpUiHostContext) {
  if (context.theme) {
    applyDocumentTheme(context.theme);
  }
  if (context.styles?.variables) {
    applyHostStyleVariables(context.styles.variables);
  }
  if (context.styles?.css?.fonts) {
    applyHostFonts(context.styles.css.fonts);
  }
}

const app = new App({ name: "__NAME__", version: "0.1.0" });

// The result of the call that opened this page.
app.ontoolresult = show;
app.onhostcontextchanged = applyHost;
app.onerror = console.error;

// A host's sandbox may omit `allow-forms`, which stops a form submitting.
button.addEventListener("click", async () => {
  if (!input.value) return;
  const args: Tools["remember"]["arguments"] = { message: input.value };
  button.disabled = true;
  try {
    const saved = await app.callServerTool({ name: "remember", arguments: args });
    if (saved.isError) {
      show(saved);
      return;
    }
    input.value = "";
    show(await app.callServerTool({ name: "recall", arguments: {} }));
  } catch (error) {
    text.className = "error";
    text.textContent = String(error);
  } finally {
    button.disabled = false;
  }
});

app.connect().then(() => {
  const context = app.getHostContext();
  if (context) {
    applyHost(context);
  }
  button.disabled = false;
});
