import { expect, test } from "nsh/test";
import type { Attachment } from "evomix-native";
import { command, openPanel } from "../requests-for-tests";

const COMPOSER = "label:Message Codex";
const SPEC = "role:button[spec.pdf, PDF, 2.4 MB]";
const SPEC_FILE = "file:///code/spec.pdf";
const LINE = "Codex gets this after your answer.";

const spec: Attachment = {
  id: "a1",
  kind: "file",
  name: "spec.pdf",
  path: "/code/spec.pdf",
  size: 2_400_000,
  copy: null,
};

/** What is stored for a message in a session: its text and its attachments, in order. */
const message = (text: string, attachments: Attachment[]) =>
  JSON.stringify({ text, message: "m1", attachments });

test("while an agent waits for an answer, a dropped file is added, and the line says it goes after the answer", async () => {
  const { app, wait } = await openPanel(
    { 2: command() },
    { answers: { "Host.attachFile": () => ({ attachment: spec, problem: null }) } },
  );

  await app.dropFiles(COMPOSER, [SPEC_FILE]);
  await app.waitUntil(() => app.layout(SPEC) !== null);
  expect(app.texts()).toContain(LINE);

  await wait([]);
  expect(app.texts()).not.toContain(LINE);
  expect(app.layout(SPEC)).not.toBeNull();
});

test("a message of only files says the agent gets it after the answer", async () => {
  const { app } = await openPanel(
    { 2: command() },
    { storage: { "draft.s1": message("", [spec]) } },
  );

  await app.waitUntil(() => app.layout(SPEC) !== null);
  expect(app.texts()).toContain(LINE);
});
