import {
  Check,
  ChevronRight,
  LoaderCircle,
  MessageCircleQuestionMark,
  Square,
  X,
} from "lucide";
import { Text, View } from "nsh";
import type { JSX } from "nsh";
import { Button as BaseButton, Collapsible } from "nsh/base";
import { t } from "nsh/i18n";
import { Icon } from "./icon";
import { quick } from "./motion";

export type ToolStatus = "running" | "waiting" | "done" | "failed" | "refused" | "stopped";

const STATUS = {
  running: {
    icon: LoaderCircle,
    class: "size-4 animate-spin tint-muted-foreground motion-reduce:animate-none",
  },
  waiting: { icon: MessageCircleQuestionMark, class: "size-4 tint-warning" },
  done: { icon: Check, class: "size-4 tint-success" },
  failed: { icon: X, class: "size-4 tint-destructive-text" },
  refused: { icon: X, class: "size-4 tint-muted-foreground" },
  stopped: { icon: Square, class: "size-4 tint-muted-foreground" },
};

const ROW = "flex-row items-center gap-2 px-3 py-2";

export interface ToolCallProps {
  name: string;
  /** What it works on, such as a file or a command. */
  summary?: string;
  status: ToolStatus;
  /** Whether `children` shows, which the screen keeps, because a list reuses its rows for other calls. */
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** What opens below the line. */
  children: JSX.Element;
  /** What shows below the call. While it is closed, only when `notesSayMore` is set. */
  notes?: JSX.Element;
  /** Whether `notes` says more than the status, such as a reason or a permission for the session. */
  notesSayMore?: boolean;
}

/** A tool the agent used, which opens on a press, also while it runs. */
export function ToolCall(props: ToolCallProps) {
  return (
    <View class="gap-1.5">
      <View class="overflow-hidden rounded-md border border-border">
        <Collapsible open={props.open} reveal content={props.children}>
          <BaseButton
            class={`${ROW} ${quick} hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring`}
            accessibilityLabel={[props.name, props.summary, t(`ui.${props.status}`)]
              .filter(Boolean)
              .join(", ")}
            expanded={props.open}
            onPress={() => props.onOpenChange(!props.open)}
          >
            <Summary call={props} />
            <Icon
              icon={ChevronRight}
              class={`size-4 tint-muted-foreground ${quick} ${props.open ? "rotate-90" : ""}`}
            />
          </BaseButton>
        </Collapsible>
      </View>
      {props.open || props.notesSayMore ? props.notes : null}
    </View>
  );
}

function Summary(props: { call: ToolCallProps }) {
  return (
    <>
      <Icon icon={STATUS[props.call.status].icon} class={STATUS[props.call.status].class} />
      <Text class="shrink truncate text-sm font-medium text-foreground">{props.call.name}</Text>
      <Text class="flex-1 truncate text-sm text-muted-foreground">{props.call.summary ?? ""}</Text>
      <Text class="text-xs text-muted-foreground">{t(`ui.${props.call.status}`)}</Text>
    </>
  );
}

/** Text that a tool call shows when it opens: selectable, in a monospace font. */
export function ToolText(props: { text: string }) {
  return (
    <View class="border-t border-border px-3 py-2">
      <Text class="select-text font-mono text-xs text-foreground">{props.text}</Text>
    </View>
  );
}
