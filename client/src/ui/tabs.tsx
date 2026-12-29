import { Text } from "nsh";
import { Tab, Tabs as BaseTabs } from "nsh/base";
import { quick } from "./motion";

const TAB = `group mb-1 h-7 flex-row items-center justify-center rounded-md px-2.5 ${quick} hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-60`;

export interface TabItem<Value extends string> {
  value: Value;
  label: string;
  disabled?: boolean;
}

export interface TabsProps<Value extends string> {
  /** What screen readers call the row of tabs. */
  label: string;
  tabs: readonly TabItem<Value>[];
  value: Value;
  onChange: (value: Value) => void;
}

/** The row of tabs. The screen shows what belongs to the selected one. */
export function Tabs<Value extends string>(props: TabsProps<Value>) {
  return (
    <BaseTabs
      accessibilityLabel={props.label}
      orientation="horizontal"
      class="flex-row gap-1 border-b border-border"
      indicatorClass="-bottom-px h-0.5 bg-primary"
    >
      <Each of={props.tabs} key={(tab) => tab.value}>
        {(tab) => (
          <Tab
            class={TAB}
            selected={tab().value === props.value}
            disabled={tab().disabled}
            onPress={() => props.onChange(tab().value)}
          >
            <Text class="text-sm font-medium text-muted-foreground group-selected:text-foreground">
              {tab().label}
            </Text>
          </Tab>
        )}
      </Each>
    </BaseTabs>
  );
}
