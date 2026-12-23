<script lang="ts">
import { onMount } from "svelte";
import {
  App,
  applyDocumentTheme,
  applyHostFonts,
  applyHostStyleVariables,
  type McpUiHostContext,
} from "@modelcontextprotocol/ext-apps";
import type { Tools } from "../crab.d.ts";

type Saved = Tools["recall"]["result"];
type CallToolResult = Awaited<ReturnType<App["callServerTool"]>>;

let app = $state.raw<App | null>(null);
// The last result shown: the call that opened this page, then each refresh.
let result = $state.raw<CallToolResult | null>(null);
let failure = $state<string | null>(null);
let draft = $state("");
let saving = $state(false);

const saved = $derived(result && !result.isError ? (result.structuredContent as Saved) : null);
const error = $derived.by(() => {
  if (failure) return failure;
  if (!result?.isError) return null;
  const block = result.content.find((block) => block.type === "text");
  return block?.type === "text" ? block.text : "The call failed.";
});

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

onMount(async () => {
  const instance = new App({ name: "__NAME__", version: "0.1.0" });
  instance.ontoolresult = (opened) => {
    result = opened;
  };
  instance.onhostcontextchanged = applyHost;
  instance.onerror = console.error;
  await instance.connect();
  const context = instance.getHostContext();
  if (context) {
    applyHost(context);
  }
  app = instance;
});

async function save() {
  if (!app || !draft) return;
  const args: Tools["remember"]["arguments"] = { message: draft };
  saving = true;
  failure = null;
  try {
    const remembered = await app.callServerTool({ name: "remember", arguments: args });
    if (remembered.isError) {
      result = remembered;
      return;
    }
    draft = "";
    result = await app.callServerTool({ name: "recall", arguments: {} });
  } catch (caught) {
    failure = String(caught);
  } finally {
    saving = false;
  }
}
</script>

<main>
  {#if error}
    <p class="error">{error}</p>
  {:else if !result}
    <p class="empty">Loading…</p>
  {:else if saved?.message == null}
    <p class="empty">Nothing saved yet.</p>
  {:else}
    <p>{saved.message}</p>
  {/if}
  <!-- A host's sandbox may omit `allow-forms`, which stops a form submitting. -->
  <div class="compose">
    <input bind:value={draft} placeholder="A new message">
    <button onclick={save} disabled={!app || saving}>Save</button>
  </div>
</main>
