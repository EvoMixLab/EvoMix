import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openEdges } from "./open-edges";

const HOST = "role:checkbox[Allow registry.npmjs.org for this session]";
const LOCKED = "role:checkbox[Allow these rights for the whole session]";
const OWN = "role:checkbox[My own answer]";

describe("check boxes", () => {
  test("a press on the box, the label or the explanation checks it", async () => {
    const app = await openGallery();
    const checked = () => app.accessibility(HOST)?.checked;
    expect(checked()).toBe("false");

    await app.press(HOST, { position: { x: 8, y: 10 } });
    expect(checked()).toBe("true");
    await app.press("text:Allow registry.npmjs.org for this session");
    expect(checked()).toBe("false");
    await app.press("text:Everything over https, on the same port.");
    expect(checked()).toBe("true");
  });

  test("Space changes it, and Return too", async () => {
    const app = await openGallery();

    await app.type("label:Another test", "x");
    await app.keyboard.press("shift+tab");
    for (const [key, checked] of [
      ["space", "false"],
      ["enter", "true"],
    ] as const) {
      await app.keyboard.press(key);
      expect(app.accessibility(OWN)?.checked).toBe(checked);
    }
  });

  test("screen readers hear its label, its explanation and whether it is checked", async () => {
    const app = await openGallery();

    expect(app.accessibility(HOST)).toMatchObject({
      name: "Allow registry.npmjs.org for this session",
      description: "Everything over https, on the same port. Until you stop Codex or quit EvoMix.",
      checked: "false",
    });
  });

  test("the rights sample says how long its rights last", async () => {
    const app = await openGallery();

    expect(app.accessibility(LOCKED)).toMatchObject({
      name: "Allow these rights for the whole session",
      description: "Until you stop Codex or quit EvoMix.",
    });
  });

  test("what stands below it is no part of it", async () => {
    const app = await openGallery();

    expect(app.count("label:Another test")).toBe(1);
    expect(app.count(`${OWN} >> label:Another test`)).toBe(0);
  });

  test("a disabled one does not change", async () => {
    const app = await openGallery();

    await expect(app.press(LOCKED)).rejects.toMatchObject({ code: "ERR_NSH_TEST_DISABLED" });

    expect(app.accessibility(LOCKED)).toMatchObject({ disabled: true, checked: "true" });
  });

  test("the screen decides whether it is checked", async () => {
    const app = await openEdges();

    await app.press("role:checkbox[Held checked]");

    expect(app.accessibility("role:checkbox[Held checked]")?.checked).toBe("true");
  });
});
