import { CircleAlert, Info, TriangleAlert } from "lucide";
import type { IconNode } from "lucide";
import { Text, View } from "nsh";
import { Button } from "./button";
import { whenFocusGoes } from "./focus";
import { Icon } from "./icon";

export type NoticeTone = "neutral" | "warning" | "destructive";

export interface NoticeAction {
  label: string;
  icon?: IconNode;
  /** It is under way, so a press does nothing. */
  loading?: boolean;
  onPress: () => void;
}

export interface NoticeProps {
  /** Decides the color and the icon. */
  tone?: NoticeTone;
  title: string;
  /** Can be selected. */
  text?: string;
  /** At most two. */
  actions?: readonly NoticeAction[];
}

const TONES: Record<NoticeTone, { icon: IconNode; box: string; tint: string }> = {
  neutral: { icon: Info, box: "border-border bg-card", tint: "tint-muted-foreground" },
  warning: { icon: TriangleAlert, box: "border-warning/30 bg-warning/5", tint: "tint-warning" },
  destructive: {
    icon: CircleAlert,
    box: "border-destructive/30 bg-destructive/5",
    tint: "tint-destructive-text",
  },
};

/** A problem or a note that belongs to a screen, such as above the composer. */
export function Notice(props: NoticeProps) {
  const tone = () => TONES[props.tone ?? "neutral"];
  return (
    <View class={`flex-row gap-3 rounded-lg border p-3 ${tone().box}`} testID="notice-box">
      <Icon icon={tone().icon} class={`mt-0.5 size-4 ${tone().tint}`} />
      <View class="flex-1 gap-2">
        <View class="gap-0.5">
          <Text class="text-sm font-medium text-foreground">{props.title}</Text>
          <If when={props.text}>
            <Text class="select-text text-sm text-muted-foreground">{props.text}</Text>
          </If>
        </View>
        <If when={props.actions?.length}>
          <Actions of={props.actions ?? []} />
        </If>
      </View>
    </View>
  );
}

function Actions(props: { of: readonly NoticeAction[] }) {
  const focus = whenFocusGoes();
  return (
    <View class="flex-row flex-wrap gap-2" {...focus}>
      <Each of={props.of} key={({ label }) => label}>
        {(action) => (
          <Button
            label={action().label}
            icon={action().icon}
            variant="outline"
            size="small"
            loading={action().loading}
            onPress={() => action().onPress()}
          />
        )}
      </Each>
    </View>
  );
}
