import type { App } from "nsh/test";
import type {
  AgentKind,
  Answer,
  Exact,
  FileChange,
  Offer,
  OfferKind,
  OpenRequest,
  Problem,
  RequestTopic,
  Row,
} from "evomix-native";
import { openSession, session } from "./open-screens";
import type { ScreenOptions } from "./open-screens";
import { message, part } from "./rows-for-tests";

export const PANEL = "id:request-panel";
export const COMPOSER = "label:Message Codex";
export const ALLOW = "role:button[Allow Once]";
export const REFUSE = "role:button[Refuse]";
export const MORE_WAYS = "role:button[More Ways to Refuse]";

/** Longer than the panel ignores presses. */
const CALM = 750;

/** A text in which nothing is hidden. */
export const exact = (text: string, change: Partial<Exact> = {}): Exact => ({
  pieces: text === "" ? [] : [{ kind: "text", text, count: 1 }],
  end: [],
  missing: 0,
  hasMarks: false,
  lines: text.split("\n").length,
  original: text,
  ...change,
});

/** Codex wants to run "npm test" in the folder of the session. */
export const command = (change: Partial<OpenRequest> = {}): OpenRequest => ({
  topic: "command",
  subagent: null,
  reason: null,
  refusals: { endsTurn: true, goesOn: true, withReason: true },
  text: exact("npm test"),
  markdown: null,
  folder: exact("/code/web-shop"),
  shell: exact("/bin/zsh"),
  target: null,
  address: null,
  protocol: null,
  server: null,
  tool: null,
  about: null,
  input: [],
  rights: [],
  files: [],
  details: [],
  offers: [],
  onlySubagent: false,
  ...change,
});

/** One line of a file in the folder of the session gets another one in its place. */
export const file = (change: Partial<FileChange> = {}): FileChange => ({
  path: exact("/code/web-shop/src/cookie.ts"),
  kind: "change",
  to: null,
  toLeadsTo: null,
  leadsTo: null,
  isOutside: false,
  difference: exact("@@ -1 +1 @@\n-old\n+new\n"),
  added: 1,
  removed: 1,
  notCompared: null,
  ...change,
});

/** A request of another kind, with what it has to have. */
export const asks = (topic: RequestTopic, change: Partial<OpenRequest> = {}): OpenRequest =>
  command({ topic, text: null, folder: null, shell: null, ...change });

export const files = (changes: FileChange[], change: Partial<OpenRequest> = {}): OpenRequest =>
  asks("change", { files: changes, ...change });

/** The tool "create_issue" of the MCP server "github". */
export const tool = (change: Partial<OpenRequest> = {}): OpenRequest =>
  asks("tool", { server: exact("github"), tool: exact("create_issue"), ...change });

export const offer = (kind: OfferKind, ...texts: string[]): Offer => ({
  kind,
  texts: texts.map((text) => exact(text)),
  commands: [],
});

export const sameCommand = offer("sameCommand", "/code/web-shop");

/** The name is what screen readers say, and the text what people see. */
export const shows = (app: App, text: string) => app.texts().includes(text);

/** Lets so much time pass that the panel takes presses. */
export const calm = (app: App) => app.clock!.runFor(CALM);

/**
 * Steps back with Shift and Tab from the list of sessions, which has the focus at first, around the
 * end of the window. After `app.type` and `app.press`, the list would go on taking Return and Space.
 */
export async function stepBack(app: App, stops: number) {
  for (let stop = 0; stop < stops; stop++) await app.keyboard.press("shift+tab");
}

/** New Session stands before the list, Stop at the end of the window, and the text field before it. */
export const reachComposer = (app: App) => stepBack(app, 3);

/** The button that allows stands right before the text field. */
export const reachAllow = (app: App) => stepBack(app, 4);

/** The first stop of Tab after the title shows the panel larger, if no other request is open. */
export async function isOnTitle(app: App) {
  await app.keyboard.press("tab");
  await app.keyboard.press("enter");
  return app.count("role:button[Show Smaller]") === 1;
}

/** Whether the next key goes into the text field of the composer. */
export async function isInComposer(app: App) {
  const before = app.value(COMPOSER) ?? "";
  await app.keyboard.press("x");
  return app.value(COMPOSER) === `${before}x`;
}

interface PanelOptions extends ScreenOptions {
  /** The requests that are open at first. Without it, all of them. */
  open?: number[];
  rows?: Row[];
  agent?: AgentKind;
  /** What the host says to each answer. Without it, it takes them all. */
  takes?: (request: number) => Problem | null | Promise<Problem | null>;
}

/** Opens a session that waits for answers to these requests, by their numbers. */
export async function openPanel(
  asked: Record<number, OpenRequest>,
  { open, rows = [message(1, "Go")], agent, takes = () => null, ...options }: PanelOptions = {},
) {
  const given: [number, Answer][] = [];
  const read: [number, boolean][] = [];
  const waiting = (requests: number[]) =>
    session({
      state: requests.length > 0 ? "needsAnswer" : "working",
      running: true,
      agent: agent ?? "codex",
      requests,
      waitsSince: requests.length > 0 ? 1 : null,
    });
  const screens = await openSession(part(rows), {
    sessions: [waiting(open ?? Object.keys(asked).map(Number))],
    ...options,
    answers: {
      "Host.request": async (_session: string, number: number, whole: boolean) => {
        read.push([number, whole]);
        return { request: asked[number] ?? null, problem: null };
      },
      "Host.answer": async (_session: string, number: number, answer: Answer) => {
        given.push([number, answer]);
        return takes(number);
      },
      ...options.answers,
    },
  });
  /** Says which requests are open now. */
  const wait = (requests: number[]) => screens.tell([waiting(requests)]);
  return { ...screens, given, read, wait };
}

/** An answer as the host gets it. */
export const allowed = (...grants: number[]): Answer => ({
  kind: "allow",
  grants,
  reason: null,
  goesOn: false,
});

export const refused = (goesOn = false, reason: string | null = null): Answer => ({
  kind: "refuse",
  grants: [],
  reason,
  goesOn,
});
