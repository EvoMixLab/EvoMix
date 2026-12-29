import { open } from "nsh/test";
import type { OpenOptions } from "nsh/test";

/** The app with the component gallery open, as a desktop. Paths are from the test file. */
export async function openGallery(options: OpenOptions = {}) {
  const app = await open("../../App.tsx", { platform: "macos", ...options });
  await app.press("role:button[Component gallery]");
  return app;
}
