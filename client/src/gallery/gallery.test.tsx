import { describe, expect, open, test } from "nsh/test";

describe("the component gallery", () => {
  test("opens from a development build, and Back returns", async () => {
    const app = await open("../../App.tsx", { platform: "macos" });

    await app.press("role:button[Component gallery]");
    expect(app.texts()).toContain("Components");
    await app.press("role:button[Back]");
    expect(app.count("role:button[Component gallery]")).toBe(1);
  });

  test("is not offered by a release build", async () => {
    const appInfo = { id: null, name: null, version: "0.1.0", build: null, development: false };

    const app = await open("../../App.tsx", { platform: "macos", modules: { nsh: { appInfo } } });

    expect(app.count("role:button[Component gallery]")).toBe(0);
  });
});
