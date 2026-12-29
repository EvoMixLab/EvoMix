import { Check, ChevronRight, LoaderCircle, X } from "lucide";
import { signal, Text, View } from "nsh";
import { Button as BaseButton, Collapsible } from "nsh/base";
import { t } from "nsh/i18n";
import { Icon } from "./icon";
import { quick } from "./motion";

export type ToolStatus = "running" | "done" | "failed";

const STATUS = {
  running: {
    icon: LoaderCircle,
    class: "size-4 animate-spin tint-muted-foreground motion-reduce:animate-none",
  },
  done: { icon: Check, class: "size-4 tint-success" },
  failed: { icon: X, class: "size-4 tint-destructive-text" },
};

const ROW = "flex-row items-center gap-2 px-3 py-2";

export interface ToolCallProps {
  name: string;
  /** What it works on, such as a file or a command. */
  summary?: string;
  status: ToolStatus;
  output?: string;
}

/** A tool the agent used. Its output opens on a press. */
export function ToolCall(props: ToolCallProps) {
  const open = signal(false);
  return (
    <View class="overflow-hidden rounded-md border border-border">
      <If
        when={props.output}
        else={
          <View class={ROW}>
            <Summary call={props} />
          </View>
        }
      >
        <Collapsible open={open()} reveal content={<Output text={props.output ?? ""} />}>
          <BaseButton
            class={`${ROW} ${quick} hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring`}
            accessibilityLabel={[props.name, props.summary, t(`ui.${props.status}`)]
              .filter(Boolean)
              .join(", ")}
            expanded={open()}
            onPress={() => open.set(!open())}
          >
            <Summary call={props} />
            <Icon
              icon={ChevronRight}
              class={`size-4 tint-muted-foreground ${quick} ${open() ? "rotate-90" : ""}`}
            />
          </BaseButton>
        </Collapsible>
      </If>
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

function Output(props: { text: string }) {
  return (
    <View class="border-t border-border px-3 py-2">
      <Text class="select-text font-mono text-xs text-foreground">{props.text}</Text>
    </View>
  );
}
