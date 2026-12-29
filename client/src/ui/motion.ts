// How the controls move. A control takes its timing from here.

/** A change of state: hover, press, selection. */
export const quick = "transition duration-150 ease-out motion-reduce:transition-none";

/** Something that comes or goes: a menu, a tool's output. */
export const appear = "transition duration-200 ease-out motion-reduce:transition-none";

/** How it looks before it has come and after it has gone. */
export const gone = "opacity-0 scale-95";
