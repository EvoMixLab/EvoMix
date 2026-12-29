import { open } from "nsh/test";
import type { OpenOptions } from "nsh/test";

const WINDOW: OpenOptions = { platform: "macos", width: 900, height: 1000 };

/** The edge cases of the controls, in a window that shows them all. */
export function openEdges(options: OpenOptions = {}) {
  return open("./edges.fixture.tsx", { ...WINDOW, ...options });
}

/** Long texts in a narrow column. */
export function openNarrow() {
  return open("./narrow.fixture.tsx", WINDOW);
}

/** Controls that change under the focus. */
export function openLive() {
  return open("./live.fixture.tsx", WINDOW);
}
