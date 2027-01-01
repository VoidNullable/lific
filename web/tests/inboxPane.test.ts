import { afterAll, afterEach, beforeAll, describe, expect, test } from "bun:test";
import type { Component } from "svelte";
import { createServer, type ViteDevServer } from "vite";
import { fileURLToPath } from "node:url";
import type { Issue } from "../src/lib/api";
import type { InboxEntry } from "../src/lib/inbox/inbox";

let vite: ViteDevServer | undefined;
let InboxPane: Component<any>;
let renderComponent: typeof import("svelte/server").render;

let originalWindow: PropertyDescriptor | undefined;
let originalLocalStorage: PropertyDescriptor | undefined;
let originalNavigator: PropertyDescriptor | undefined;
let globalsStubbed = false;

function restoreGlobal(
  key: "window" | "localStorage" | "navigator",
  descriptor: PropertyDescriptor | undefined,
) {
  if (descriptor) Object.defineProperty(globalThis, key, descriptor);
  else Reflect.deleteProperty(globalThis, key);
}

function setNavigator(value: unknown) {
  Object.defineProperty(globalThis, "navigator", {
    configurable: true,
    writable: true,
    value,
  });
}

beforeAll(async () => {
  originalWindow = Object.getOwnPropertyDescriptor(globalThis, "window");
  originalLocalStorage = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  originalNavigator = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  globalsStubbed = true;

  Object.defineProperty(globalThis, "window", {
    configurable: true,
    writable: true,
    value: {
      location: { origin: "http://localhost", hash: "", pathname: "/inbox", search: "" },
      addEventListener: () => {},
      removeEventListener: () => {},
      setTimeout: globalThis.setTimeout.bind(globalThis),
      clearTimeout: globalThis.clearTimeout.bind(globalThis),
    },
  });
  Object.defineProperty(globalThis, "localStorage", {
    configurable: true,
    writable: true,
    value: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
  });

  vite = await createServer({
    server: { middlewareMode: true, watch: null, hmr: false },
    appType: "custom",
    optimizeDeps: { noDiscovery: true, exclude: ["svelte"] },
    resolve: {
      alias: {
        dompurify: fileURLToPath(new URL("./dompurify.ssr.ts", import.meta.url)),
      },
    },
  });
  ({ default: InboxPane } = await vite.ssrLoadModule("/src/lib/inbox/InboxPane.svelte"));
  ({ render: renderComponent } = await vite.ssrLoadModule("svelte/server"));
}, 60_000);

afterEach(() => {
  if (globalsStubbed) {
    restoreGlobal("navigator", originalNavigator);
  }
});

afterAll(async () => {
  try {
    await vite?.close();
  } finally {
    if (globalsStubbed) {
      restoreGlobal("window", originalWindow);
      restoreGlobal("localStorage", originalLocalStorage);
      restoreGlobal("navigator", originalNavigator);
      globalsStubbed = false;
    }
  }
});

function sampleProps() {
  const issue: Issue = {
    id: 11,
    project_id: 1,
    sequence: 11,
    identifier: "LIFIC-11",
    title: "Inbox reply hint",
    description: "",
    status: "todo",
    priority: "medium",
    module_id: null,
    sort_order: 0,
    start_date: null,
    target_date: null,
    created_at: "2026-11-01 10:00:00",
    updated_at: "2026-11-02 10:00:00",
    labels: [],
  };
  const entry: InboxEntry = {
    issue,
    reasons: ["assigned"],
    later: null,
    returned: null,
  };
  return {
    entry,
    projectName: "Lific",
    unread: true,
    today: "2026-11-02",
    onOpen: () => {},
    onToggleRead: () => {},
    onLater: () => {},
    onClearWait: () => {},
    onStatus: () => {},
    onClose: () => {},
  };
}

describe("InboxPane reply shortcut hint", () => {
  test("shows ⌘ Enter to send on macOS and iOS", () => {
    setNavigator({ platform: "MacIntel" });
    const macHtml = renderComponent(InboxPane, { props: sampleProps() }).body;
    expect(macHtml).toContain("⌘ Enter to send");
    expect(macHtml).not.toContain("Ctrl Enter to send");

    setNavigator({ platform: "", userAgentData: { platform: "macOS" } });
    const uaDataHtml = renderComponent(InboxPane, { props: sampleProps() }).body;
    expect(uaDataHtml).toContain("⌘ Enter to send");

    setNavigator({ platform: "iPhone" });
    const iosHtml = renderComponent(InboxPane, { props: sampleProps() }).body;
    expect(iosHtml).toContain("⌘ Enter to send");
  });

  test("shows Ctrl Enter to send on non-Apple platforms and when navigator is unavailable", () => {
    setNavigator({ platform: "Win32" });
    const winHtml = renderComponent(InboxPane, { props: sampleProps() }).body;
    expect(winHtml).toContain("Ctrl Enter to send");
    expect(winHtml).not.toContain("⌘ Enter to send");

    setNavigator({ platform: "Linux x86_64" });
    const linuxHtml = renderComponent(InboxPane, { props: sampleProps() }).body;
    expect(linuxHtml).toContain("Ctrl Enter to send");

    setNavigator(undefined);
    const ssrHtml = renderComponent(InboxPane, { props: sampleProps() }).body;
    expect(ssrHtml).toContain("Ctrl Enter to send");
  });
});
