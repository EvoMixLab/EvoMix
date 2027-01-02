import type { Attachment, GrantLine, Part, RequestLine, Row, ToolText } from "evomix-native";
import { LOGIN } from "./gallery/pictures";
import { problem } from "./open-screens";

export const DISK_FULL = problem("database", null, "disk is full");

function row(number: number, change: Partial<Row>): Row {
  return {
    number,
    kind: "answer",
    text: "",
    message: null,
    mark: null,
    tool: null,
    status: null,
    output: null,
    exit: null,
    requests: [],
    attachments: [],
    ...change,
  };
}

/** A message with the identifier "m<number>". */
export const message = (number: number, text: string, mark: Row["mark"] = null) =>
  row(number, { kind: "message", text, message: `m${number}`, mark });

export const answer = (number: number, text: string) => row(number, { text });

/** A message that the person sent with these attachments. */
export const sent = (number: number, text: string, attachments: readonly Attachment[]) =>
  row(number, { kind: "message", text, message: `m${number}`, attachments: [...attachments] });

const login: Attachment = {
  id: "7c9e",
  kind: "picture",
  name: "login.png",
  path: null,
  size: 1_500_000,
  copy: LOGIN,
};
/** A message with the picture "login.png". */
export const withPicture = (number: number) => sent(number, "Look", [login]);
/** Opens that picture large. */
export const PICTURE = "role:button[Picture login.png]";
export const LARGE = "role:dialog[login.png]";

/** A call of "shell" that has ended, with its output in the next event. */
export const tool = (number: number, change: Partial<Row> = {}) =>
  row(number, {
    kind: "tool",
    tool: "shell",
    text: `step ${number}`,
    status: "done",
    output: number + 1,
    ...change,
  });

/** The command "npm test", which nobody has answered yet. */
export const line = (number: number, change: Partial<RequestLine> = {}): RequestLine => ({
  number,
  topic: "command",
  summary: "npm test",
  count: 1,
  subagent: null,
  server: null,
  outcome: null,
  grants: [],
  onlySubagent: false,
  reason: null,
  replies: [],
  ...change,
});

/** What was allowed for the session. */
export const allowedFor = (...grants: GrantLine[]): Partial<RequestLine> => ({
  outcome: "allowed",
  grants,
});

/** A request that belongs to no tool call. */
export const request = (number: number, change: Partial<RequestLine> = {}) =>
  row(number, { kind: "request", requests: [line(number, change)] });

/** Many tool calls, which fill several screens. */
export const calls = (count: number, from = 1) =>
  Array.from({ length: count }, (_, index) => tool(from + 2 * index));

export const failure = (number: number, text: string) => row(number, { kind: "problem", text });

/** Says how the agent has gone. */
export function end(number: number, kind: "stopped" | "ended" | "interrupted") {
  const crash = { exit: "exit status: 3", text: "out of memory" };
  return row(number, kind === "ended" ? { kind, ...crash } : { kind });
}

export const part = (rows: Row[], change: Partial<Part> = {}): Part => ({
  rows,
  more: false,
  problem: null,
  ...change,
});

export const toolText = (text: string, change: Partial<ToolText> = {}): ToolText => ({
  text,
  end: "",
  missing: 0,
  problem: null,
  ...change,
});
