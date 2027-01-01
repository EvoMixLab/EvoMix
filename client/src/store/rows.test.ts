import { signal } from "nsh";
import { describe, expect, test } from "nsh/test";
import type { Row } from "evomix-native";
import { answer, message, request, tool } from "../rows-for-tests";
import type { Entry } from "./rows";
import { isBelow } from "./rows";

const entry = (row: Row): Entry => ({ number: row.number, kind: row.kind, row: signal(row) });

describe("what an agent's writing goes on across", () => {
  test("a message does not end an answer", () => {
    expect(isBelow(entry(message(1, "Hi")))).toBe(true);
  });

  test("a request of a subagent does not end an answer", () => {
    expect(isBelow(entry(request(2, { subagent: "Explore" })))).toBe(true);
  });

  test("a request of a server does not end an answer", () => {
    expect(isBelow(entry(request(3, { server: "github", topic: "questions" })))).toBe(true);
  });

  test("a request of the agent itself ends an answer", () => {
    expect(isBelow(entry(request(4)))).toBe(false);
  });

  test("an answer and a tool call end it too", () => {
    expect(isBelow(entry(answer(5, "Text")))).toBe(false);
    expect(isBelow(entry(tool(6)))).toBe(false);
  });
});
