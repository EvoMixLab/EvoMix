import { describe, expect, test } from "nsh/test";
import type { Attachment } from "evomix-native";
import { openScreens, openWith, problem, waitUntil } from "../open-screens";

const COMPOSER = "label:What should the agent do?";
const SEND = "role:button[Send]";
const PICTURE = "role:button[/^Picture Pasted picture/]";
const SPEC = "role:button[spec.pdf, PDF, 2.4 MB]";
const SPEC_FILE = "file:///code/spec.pdf";
const SCREENSHOT = new URL("./screenshot.png", import.meta.url).href;
const TOO_LARGE =
  "These pictures are too large for one message. Together they can have 100 MB. Send them in several messages.";
const UNREADABLE_DRAFT = "EvoMix cannot read your unsent message.";

// A picture has a copy that the host made, and the tile shows the copy.
const picture: Attachment = {
  id: "a1",
  kind: "picture",
  name: "Pasted picture.png",
  path: null,
  size: 70,
  copy: SCREENSHOT,
};
const spec: Attachment = {
  id: "a1",
  kind: "file",
  name: "spec.pdf",
  path: "/code/spec.pdf",
  size: 2_400_000,
  copy: null,
};

describe("pictures and files in a new session", () => {
  test("a pasted picture is added as 'Pasted picture', and Start hands it over", async () => {
    const pasted: string[] = [];
    const started: unknown[] = [];
    const { app } = await openWith("Fix it", {
      answers: {
        "Host.attachData": (name: string) => {
          pasted.push(name);
          return { attachment: picture, problem: null };
        },
        "Host.start": (given: unknown) => {
          started.push(given);
          return null;
        },
      },
    });

    await app.paste(COMPOSER, { files: [SCREENSHOT] });
    await waitUntil(() => app.layout(PICTURE) !== null);
    await app.press(SEND);
    await waitUntil(() => started.length === 1);

    expect(pasted).toEqual(["Pasted picture"]);
    expect(started[0]).toMatchObject({ text: "Fix it", attachments: ["a1"] });
  });

  test("a picture that is still being prepared keeps Start off", async () => {
    const finishing: ((answer: unknown) => void)[] = [];
    const { app } = await openWith("Fix it", {
      answers: {
        // The host answers when the test says so. Until then the picture is being prepared.
        "Host.attachData": () => new Promise((finish) => finishing.push(finish)),
      },
    });

    try {
      await app.paste(COMPOSER, { files: [SCREENSHOT] });
      await waitUntil(() => finishing.length === 1 && app.texts().includes("Preparing…"));

      expect(app.enabled(SEND)).toBe(false);
    } finally {
      for (const finish of finishing) finish({ attachment: picture, problem: null });
    }
  });

  test("a message of only a picture can start a session", async () => {
    const started: unknown[] = [];
    const { app } = await openWith("", {
      answers: {
        "Host.attachData": () => ({ attachment: picture, problem: null }),
        "Host.start": (given: unknown) => {
          started.push(given);
          return null;
        },
      },
    });

    await app.paste(COMPOSER, { files: [SCREENSHOT] });
    await waitUntil(() => app.layout(PICTURE) !== null);
    expect(app.enabled(SEND)).toBe(true);
    await app.press(SEND);
    await waitUntil(() => started.length === 1);

    expect(started[0]).toMatchObject({ text: "", attachments: ["a1"] });
  });

  test("a refused start gives the text and the picture back", async () => {
    const { app } = await openWith("Fix it", {
      answers: {
        "Host.attachData": () => ({ attachment: picture, problem: null }),
        "Host.start": () => problem("attachmentTotal", null),
      },
    });

    await app.paste(COMPOSER, { files: [SCREENSHOT] });
    await waitUntil(() => app.layout(PICTURE) !== null);
    await app.press(SEND);

    await waitUntil(() => app.texts().includes(TOO_LARGE));
    expect(app.value(COMPOSER)).toBe("Fix it");
    expect(app.layout(PICTURE)).not.toBeNull();
  });

  test("pasted text of more than a million characters is added as 'Pasted text.txt'", async () => {
    const pasted: string[] = [];
    const { app } = await openWith("", {
      answers: {
        "Host.attachData": (name: string) => {
          pasted.push(name);
          return { attachment: { ...spec, name: "Pasted text.txt" }, problem: null };
        },
      },
    });

    await app.paste(COMPOSER, { text: "x".repeat(1_000_001) });
    await waitUntil(() => pasted.length === 1);

    expect(pasted).toEqual(["Pasted text.txt"]);
    expect(app.value(COMPOSER)).toBe("");
  });

  test("dropping a file adds it to the new session", async () => {
    const asked: string[] = [];
    const { app } = await openWith("", {
      answers: {
        "Host.attachFile": (file: string) => {
          asked.push(file);
          return { attachment: spec, problem: null };
        },
      },
    });

    await app.dropFiles(COMPOSER, [SPEC_FILE]);
    await waitUntil(() => app.layout(SPEC) !== null);

    expect(asked).toEqual([SPEC_FILE]);
  });

  test("an unreadable new-session draft is cleaned, not kept, and says so", async () => {
    const cleaned: unknown[] = [];
    const kept: unknown[] = [];
    const { app } = await openScreens({
      sessions: [],
      storage: { "draft.new": "{not json" },
      answers: {
        "Host.keepAttachments": (ids: string[]) => {
          kept.push(ids);
          return [];
        },
        "Host.cleanAttachments": () => {
          cleaned.push(true);
          return [];
        },
      },
    });

    await waitUntil(() => cleaned.length === 1);

    expect(kept).toEqual([]);
    expect(app.value(COMPOSER)).toBe("");
    expect(app.texts()).toContain(UNREADABLE_DRAFT);
  });
});
