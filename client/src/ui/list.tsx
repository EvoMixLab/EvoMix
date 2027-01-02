import { LoaderCircle } from "lucide";
import type { IconNode } from "lucide";
import { computed, Text, View } from "nsh";
import { Tree } from "nsh/base";
import type { TreeItem, TreeRef } from "nsh/base";
import { Icon } from "./icon";
import { quick } from "./motion";

export type Tone = "neutral" | "info" | "success" | "warning" | "destructive";

const TINTS: Record<Tone, string> = {
  neutral: "tint-muted-foreground",
  info: "tint-info",
  success: "tint-success",
  warning: "tint-warning",
  destructive: "tint-destructive-text",
};

const EMPTY_RING =
  "rounded-md focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring";
const ROW = `min-h-11 justify-center rounded-md px-2 py-1.5 ${quick} hover:bg-accent/50 selected:bg-accent focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-60`;

export interface ListItem {
  id: string;
  title: string;
  /** The line below the title. It says the state in words, so that the color is never alone. */
  detail?: string;
  trailing?: string;
  icon?: IconNode;
  tone?: Tone;
  busy?: boolean;
  disabled?: boolean;
}

export interface ListProps {
  /** What screen readers call the list. */
  label: string;
  items: readonly ListItem[];
  selected: string | null;
  onSelect: (id: string) => void;
  /** What shows while there are no items. */
  empty: string;
  /** Gets the list, which can have the keyboard focus. */
  listRef?: (list: TreeRef) => void;
  /** Layout, which gives the list a height. */
  class?: string;
}

/** A list of one kind of thing to select from, which makes only the rows in view. */
export function List(props: ListProps) {
  const byId = computed(() => new Map(props.items.map((item) => [item.id, item])));
  const rows = () =>
    props.items.map(
      (item): TreeItem => ({
        id: item.id,
        label: [item.title, item.detail, item.trailing].filter(Boolean).join(", "),
        disabled: item.disabled,
      }),
    );
  // Rows show the ring of the list, so an empty one has to draw its own.
  const box = () => `${props.items.length > 0 ? "" : EMPTY_RING} ${props.class ?? ""}`;
  return (
    <Tree
      ref={props.listRef}
      class={box()}
      accessibilityLabel={props.label}
      items={rows()}
      selected={props.selected}
      onSelectedChange={({ selected }) => props.onSelect(selected)}
      listClass="gap-0.5 p-1"
      itemClass={ROW}
      empty={<Text class="p-3 text-center text-sm text-muted-foreground">{props.empty}</Text>}
      renderItem={(entry) => (
        <Row item={byId().get(entry.id)} selected={entry.id === props.selected} />
      )}
    />
  );
}

function Row(props: { item: ListItem | undefined; selected: boolean }) {
  const testID = () => `${props.item?.id}-icon`;
  return (
    // The tree puts this in a view of its own, so the row's direction is set here.
    <View class="flex-row items-center gap-2">
      {/* The tint of a selected row is too faint to be the only sign of it. */}
      <If when={props.selected}>
        <View class="absolute -left-1.5 inset-y-1 w-0.5 rounded-full bg-primary" />
      </If>
      <View class="size-4">
        <If
          when={props.item?.busy}
          else={
            <If when={props.item?.icon}>
              {(icon) => (
                <Icon
                  icon={icon()}
                  class={`size-4 ${TINTS[props.item?.tone ?? "neutral"]}`}
                  testID={testID()}
                />
              )}
            </If>
          }
        >
          <Icon
            icon={LoaderCircle}
            class="size-4 animate-spin tint-muted-foreground motion-reduce:animate-none"
            testID={testID()}
          />
        </If>
      </View>
      <View class="flex-1">
        <Text class="truncate text-sm text-foreground">{props.item?.title}</Text>
        <If when={props.item?.detail}>
          <Text class="truncate text-xs text-muted-foreground">{props.item?.detail}</Text>
        </If>
      </View>
      <If when={props.item?.trailing}>
        <Text class="text-xs text-muted-foreground">{props.item?.trailing}</Text>
      </If>
    </View>
  );
}
