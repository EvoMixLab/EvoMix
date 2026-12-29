import { open } from "nsh/test";
import type { OpenOptions } from "nsh/test";

/** The edge cases of the controls, in a window that shows them all. */
export function openEdges(options: OpenOptions = {}) {
  return open("./edges.fixture.tsx", { platform: "macos", width: 900, height: 1000, ...options });
}
