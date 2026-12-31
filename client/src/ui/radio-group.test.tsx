import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openEdges } from "./open-edges";

const DAY = "role:radio[One day]";
const MONTH = "role:radio[30 days]";
const OWN = "role:radio[My own answer]";
const FIELD = "label:Another time";

function chosen(app: App) {
  const options = [DAY, MONTH, OWN].map((option) => app.accessibility(option)?.checked);
  expect(options).not.toContain(undefined);
  return [DAY, MONTH, OWN].filter((_unused, index) => options[index] === "true");
}

/** From the field before the group into it, as Tab goes. */
async function enterGroup(app: App) {
  await app.type("label:Another test", "x");
  await app.keyboard.press("tab");
}

describe("groups of options", () => {
  test("nothing is chosen at first, also when Tab enters the group", async () => {
    const app = await openGallery();
    expect(chosen(app)).toEqual([]);

    await enterGroup(app);

    expect(chosen(app)).toEqual([]);
  });

  test("a press chooses one and only one", async () => {
    const app = await openGallery();

    await app.press("text:What most shops do");
    expect(chosen(app)).toEqual([MONTH]);
    await app.press(DAY);
    expect(chosen(app)).toEqual([DAY]);
  });

  test("the arrow keys go through all options, and Tab goes on to the field below them", async () => {
    const app = await openGallery();

    await enterGroup(app);
    await app.keyboard.press("space");
    expect(chosen(app)).toEqual([DAY]);
    for (const option of [MONTH, OWN, DAY]) {
      await app.keyboard.press("down");
      expect(chosen(app)).toEqual([option]);
    }
    await app.keyboard.press("tab");
    await app.keyboard.press("x");

    expect(app.value(FIELD)).toBe("x");
  });

  test("the arrow keys in the field of an option change nothing", async () => {
    const app = await openGallery();

    await app.type(FIELD, "x");
    await app.keyboard.press("up");

    expect(chosen(app)).toEqual([OWN]);
  });

  test("screen readers hear the question, each option and its explanation", async () => {
    const app = await openGallery();

    const group = app.accessibility("role:radiogroup[How long should people stay signed in?]");
    const options = group?.children.filter(({ role }) => role === "radio");

    expect(options?.map(({ name, description }) => [name, description])).toEqual([
      ["One day", "Safer on shared computers"],
      ["30 days", "What most shops do"],
      ["My own answer", undefined],
    ]);
  });

  test("what belongs to an option stands below it, and is no part of it", async () => {
    const app = await openGallery();
    const option = app.layout(OWN)!;

    expect(app.layout(FIELD)!.y).toBeGreaterThanOrEqual(option.y + option.height);
    expect(app.layout(FIELD)!.x).toBeGreaterThan(option.x);
    expect(app.count(`${OWN} >> ${FIELD}`)).toBe(0);
  });

  test("a disabled group does not change", async () => {
    const app = await openEdges();

    await expect(app.press("role:radio[Not this one]")).rejects.toMatchObject({
      code: "ERR_NSH_TEST_DISABLED",
    });

    expect(app.accessibility("role:radio[This one]")).toMatchObject({
      checked: "true",
      disabled: true,
    });
  });
});
