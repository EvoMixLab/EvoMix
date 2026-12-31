import type { Part, Row, ToolText } from "evomix-native";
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
    ...change,
  };
}

/** A message with the identifier "m<number>". */
export const message = (number: number, text: string, mark: Row["mark"] = null) =>
  row(number, { kind: "message", text, message: `m${number}`, mark });

export const answer = (number: number, text: string) => row(number, { text });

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
