import { open } from "nsh/test";
import type { OpenOptions } from "nsh/test";

/** The component gallery, as a desktop. Paths are from the test file. */
export function openGallery(options: OpenOptions = {}) {
  return open("../gallery/gallery.fixture.tsx", { platform: "macos", ...options });
}
