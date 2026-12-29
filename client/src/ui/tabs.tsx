import { Text } from "nsh";
import { Tab, Tabs as BaseTabs } from "nsh/base";
import { quick } from "./motion";

const TAB = `group h-7 flex-row items-center justify-center rounded-sm px-3 ${quick} focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-60`;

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
      class="flex-row self-start rounded-md bg-muted p-0.5"
      indicatorClass="inset-y-0.5 rounded-sm bg-background shadow-xs dark:bg-input"
    >
      <Each of={props.tabs}>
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
