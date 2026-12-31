import { expect, test } from "nsh/test";
import { at, session } from "../open-screens";
import { show, take } from "../store/sessions";
import { sessionLines } from "./session-lines";

test("only the line of a session that has changed is made again", () => {
  const [one, two] = [session({ id: "one" }), session({ id: "two", lastMessage: at(29, 9, 0) })];
  take([one, two]);
  const lines = sessionLines(() => at(30, 0, 0));
  const before = lines();

  take([{ ...one, state: "working" }]);
  const after = lines();
  expect(after[0]).toMatchObject({ id: "one", busy: true });
  expect(after[1]).toBe(before[1]);

  // Its mark goes when somebody opens it.
  take([one]);
  expect(lines()[0]).toMatchObject({ id: "one", tone: "success" });
  show({ name: "session", id: "one" });
  expect(lines()[0]?.tone).toBeUndefined();
  expect(lines()[1]).toBe(before[1]);
});
