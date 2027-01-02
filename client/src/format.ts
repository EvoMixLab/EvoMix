import {
  cleanup,
  computed,
  effect,
  lifecycle,
  locale,
  localeSettings,
  signal,
  wakeCount,
} from "nsh";
import { t } from "nsh/i18n";
import { homedir } from "os";

const DAY = 24 * 60 * 60_000;

/** Midnight at the beginning of the day that this moment is in, or of a later day. */
function startOfDay(time: number, later = 0) {
  const date = new Date(time);
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() + later).getTime();
}

/** The beginning of the current day. A component calls it once, and it changes at midnight. */
export function today() {
  const midnights = signal(0);
  const now = computed(() => {
    // A Mac that sleeps holds up its timers, and after a journey it can be another day.
    void [midnights(), wakeCount(), lifecycle(), localeSettings()];
    return Date.now();
  });
  effect(() => {
    const next = () => midnights.update((count) => count + 1);
    const timer = setTimeout(next, startOfDay(now(), 1) - now());
    cleanup(() => clearTimeout(timer));
  });
  return computed(() => startOfDay(now()));
}

/** Making one takes much longer than using it. */
const formats = computed(() => {
  const day = { month: "short", day: "numeric" } as const;
  const { hourCycle } = localeSettings();
  return {
    time: new Intl.DateTimeFormat(locale(), { hour: "numeric", minute: "2-digit", hourCycle }),
    day: new Intl.DateTimeFormat(locale(), day),
    date: new Intl.DateTimeFormat(locale(), { ...day, year: "numeric" }),
    whole: new Intl.NumberFormat(locale(), { maximumFractionDigits: 0 }),
    tenths: new Intl.NumberFormat(locale(), { minimumFractionDigits: 1, maximumFractionDigits: 1 }),
    list: new Intl.ListFormat(locale(), { type: "unit", style: "short" }),
    all: new Intl.ListFormat(locale(), { type: "conjunction" }),
  };
});

/** Says when something was: "14:32", "Yesterday", "Dec 28" or "Dec 28, 2025". */
export function when(time: number, now: number) {
  // A day can have 23 or 25 hours.
  const days = Math.round((startOfDay(now) - startOfDay(time)) / DAY);
  if (days <= 0) return formats().time.format(time);
  if (days === 1) return t("time.yesterday");
  const isThisYear = new Date(time).getFullYear() === new Date(now).getFullYear();
  return (isThisYear ? formats().day : formats().date).format(time);
}

/** "119 KB", which has 1,000 bytes as in the Finder. */
export function size(bytes: number) {
  return t("size", { kilobytes: formats().whole.format(Math.ceil(bytes / 1_000)) });
}

/** "1.5", with one decimal place as the locale writes it. */
export function tenths(number: number) {
  return formats().tenths.format(number);
}

/** "1,234" */
export const formatCount = (count: number) => formats().whole.format(count);

const APOSTROPHES = "'`\u00b4\u02b9\u02bc\u2018-\u201b\u2032\u2035\uff07\uff40";
const QUOTES =
  "\"\u02ba\u02dd\u02ee\u05f4\u201c-\u201f\u2033\u2036\u275d\u275e\u3003\u301d-\u301f\uff02";
/** What looks like a quotation mark. Two apostrophes do, too. */
const ENDS = new RegExp(
  `[${APOSTROPHES}]*[${QUOTES}][${APOSTROPHES}${QUOTES}]*|[${APOSTROPHES}]{2,}`,
  "g",
);

/** A name from elsewhere for a place between quotation marks, which it must not seem to end. */
export const quoted = (name: string) => name.replace(ENDS, "'");

/** Blanks of every kind, and letters that show nothing. */
const BLANK = /[\p{Z}\p{C}\u115f\u1160\u2800\u3164\uffa0]/u;

/** Whether a name from elsewhere could go on like a sentence of EvoMix. */
export const hasBlank = (name: string) => BLANK.test(name);

/** A name from elsewhere, between quotation marks if it has blanks. */
export const named = (name: string) =>
  hasBlank(name) ? t("named", { name: quoted(name) }) : name;

/** "one, two" */
export const list = (texts: readonly string[]) => formats().list.format(texts);

/** "one, two, and three" */
export const listAll = (texts: readonly string[]) => formats().all.format(texts);

/** "10 minutes" or "90 seconds" */
export function duration(milliseconds: number) {
  const seconds = milliseconds / 1_000;
  const isWhole = seconds >= 60 && seconds % 60 === 0;
  const [count, unit] = isWhole ? [seconds / 60, "minute"] : [seconds, "second"];
  const style = { style: "unit", unit, unitDisplay: "long" } as const;
  return new Intl.NumberFormat(locale(), style).format(count);
}

/** "~/code/web-shop" */
export function shortPath(path: string) {
  const home = homedir();
  const isInside = path === home || path.startsWith(`${home}/`);
  return isInside ? `~${path.slice(home.length)}` : path;
}

/** "web-shop" */
export function folderName(path: string) {
  return path.slice(path.lastIndexOf("/") + 1) || path;
}
