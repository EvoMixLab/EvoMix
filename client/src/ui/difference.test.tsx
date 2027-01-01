import { describe, expect, open, test } from "nsh/test";

describe("inline difference", () => {
  test("a patch draws its lines, the lines it skips and its hidden characters", async () => {
    const app = await open("./difference.fixture.tsx", { platform: "macos" });

    const shown = app.texts().join("\n");

    expect(shown).toContain("second changed");
    expect(shown).toContain("14");
    expect(shown).toContain("10 unchanged lines");
    expect(shown).toContain("The line above has no line break at its end");
    expect(app.spanStyle("text:⟨U+202E⟩").backgroundColor).toBeTruthy();
  });
});
