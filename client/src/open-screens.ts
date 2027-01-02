import { open } from "nsh/test";
import type { App, OpenOptions } from "nsh/test";
import type {
  AgentReport,
  News,
  Part,
  Problem,
  ProblemCode,
  SessionSummary,
  ToolText,
} from "evomix-native";

export const CODEX: AgentReport = {
  agent: "codex",
  status: "ready",
  found: "0.180.0",
  needed: "0.160.0",
  path: "/bin/codex",
  reason: null,
};

export const CLAUDE: AgentReport = {
  ...CODEX,
  agent: "claudeCode",
  found: "2.1.400",
  needed: "2.1.335",
  path: "/bin/claude",
};

/** An answer for each function of the host, so that no test reaches a real shell or agent. */
export const NO_HOST = {
  "Host.open": null,
  "Host.onSessions": null,
  "Host.agents": { agents: [CODEX], problem: null },
  "Host.models": { models: [], problem: null },
  "Host.trust": null,
  "Host.start": null,
  "Host.send": null,
  "Host.request": { request: null, problem: null },
  "Host.answer": null,
  "Host.stop": null,
  "Host.close": async () => null,
  "Host.attachFile": { attachment: null, problem: null },
  "Host.attachData": { attachment: null, problem: null },
  "Host.detach": null,
  "Host.keepAttachments": [],
  "Host.cleanAttachments": [],
};

const NO_ROWS: Part = { rows: [], more: false, problem: null };
const NO_NEWS: News = {
  text: "",
  taken: null,
  blocked: [],
  tools: [],
  requests: [],
  rows: [],
  problem: null,
};

/** Opens the app itself, at the page of the server. Paths are from the test file. */
export async function openServerPage(options: OpenOptions = {}) {
  const app = await open("../../App.tsx", {
    platform: "macos",
    ...options,
    modules: { "evomix-native": NO_HOST, ...options.modules },
  });
  await app.press("role:button[Server]");
  return app;
}

/** What the host answers when something does not work. */
export function problem(code: ProblemCode, path: string | null, reason?: string): Problem {
  return { code, path, reason: reason ?? null, repository: null, attachment: null };
}

/** Fails rather than waits forever, so a host that never answers shows as a failed test. */
export async function waitUntil(holds: () => boolean) {
  const until = Date.now() + 5000;
  while (!holds() && Date.now() < until) await new Promise((done) => setTimeout(done, 0));
  if (!holds()) throw new Error("the condition did not hold within five seconds");
}

/** A moment on this day of December 2026. */
export function at(day: number, hour: number, minute: number, second = 0): number {
  return new Date(2026, 11, day, hour, minute, second).getTime();
}

export function session(change: Partial<SessionSummary> = {}): SessionSummary {
  return {
    id: "s1",
    title: "Fix the login",
    state: "finished",
    running: false,
    agent: "codex",
    model: null,
    folder: "/code/web-shop",
    lastMessage: at(30, 14, 32),
    requests: [],
    ...change,
  };
}

export interface ScreenOptions extends Pick<OpenOptions, "storage" | "width"> {
  /** What the host tells first. Without them it has not told anything yet. */
  sessions?: SessionSummary[];
  /** Replaces some of the answers in `NO_HOST`. */
  answers?: Record<string, {} | null | ((...given: never[]) => unknown)>;
  /** Stand-ins for the modules of nsh. */
  modules?: OpenOptions["modules"];
  /** Gives the rows before those that the app knows. Without it, a session has none. */
  earlier?: (session: string) => Part | Promise<Part>;
  /** Gives the input or output of a tool. */
  toolText?: (asked: { event: number; whole: boolean }) => ToolText | Promise<ToolText>;
}

/** Opens the screens half a minute before midnight, on December 30, 2026. */
export async function openScreens(options: ScreenOptions = {}) {
  const reads = {
    earlier: options.earlier ?? (() => NO_ROWS),
    toolText: options.toolText ?? (() => null),
  };
  const app: App = await open("../screens.fixture.tsx", {
    platform: "macos",
    width: options.width ?? 1080,
    height: 720,
    clock: { time: at(30, 23, 59, 30) },
    localeSettings: { hourCycle: "h23" },
    storage: options.storage,
    modules: {
      ...options.modules,
      // `nsh.json` lets the app call nothing outside, and that includes a test.
      nsh: {
        ...options.modules?.nsh,
        "host.call": (name: keyof typeof reads, asked: never) => reads[name](asked),
      },
      "evomix-native": { ...NO_HOST, ...options.answers },
    },
  });
  const tell = (changed: SessionSummary[]) => app.host.send("sessions", changed);
  /** Says what has happened in a session. */
  const report = (session: string, news: Partial<News>) =>
    app.host.send(`news.${session}`, { ...NO_NEWS, ...news });
  if (options.sessions) await tell(options.sessions);
  return { app, tell, report };
}

type Parts = Required<Pick<ScreenOptions, "earlier">>;

/** Opens the session "Fix the login", whose identifier is "s1". It has one part or several. */
export async function openSession(content: Part | Parts, options: ScreenOptions = {}) {
  const { earlier } = "earlier" in content ? content : { earlier: () => content };
  const screens = await openScreens({ sessions: [session()], earlier, ...options });
  await screens.app.press("role:treeitem[/^Fix the login/]");
  return screens;
}

/** The page for a new session, with this text, after a session with Codex in "web-shop". */
export function openWith(text: string, options: ScreenOptions = {}) {
  const setup = { session: "n1", folder: "/code/web-shop", agent: "codex", model: null };
  const draft = JSON.stringify({ text, message: "m1", setup });
  return openScreens({ sessions: [], storage: { "draft.new": draft }, ...options });
}
