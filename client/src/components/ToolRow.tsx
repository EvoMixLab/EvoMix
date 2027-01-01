import { Clipboard, Text, View } from "nsh";
import { t } from "nsh/i18n";
import type { Row, ToolText } from "evomix-native";
import { tellFailure } from "../failure";
import { size } from "../format";
import type { ToolCalls } from "../store/tool-calls";
import { Button } from "../ui/button";
import { ToolCall } from "../ui/tool-call";
import { Decision } from "./RequestLines";
import { saysMore } from "./request-text";
import { Unreadable } from "./Unreadable";

export interface ToolRowProps {
  row: Row;
  calls: ToolCalls;
  /** The name of the agent. */
  agent: string;
}

/** A tool that the agent has used. A press shows what went in and what came out. */
export function ToolRow(props: ToolRowProps) {
  const isOpen = () => props.calls.isOpen(props.row);
  /** Whether the output can still come. */
  const isAtWork = () => props.row.status === "running" || props.row.status === "waiting";
  /** While the call is closed, only the decisions that say more show below it. */
  const decided = () =>
    props.row.requests.filter((line) => line.outcome !== null && (isOpen() || saysMore(line)));
  return (
    <ToolCall
      name={props.row.tool ?? ""}
      summary={props.row.text}
      status={props.row.status ?? "running"}
      open={isOpen()}
      onOpenChange={() => props.calls.toggle(props.row)}
      notes={
        <Each of={decided()}>{(line) => <Decision line={line()} agent={props.agent} />}</Each>
      }
      notesSayMore={decided().some(saysMore)}
    >
      <Side label={t("tool.input")} event={props.row.number} calls={props.calls} />
      <Side
        label={t("tool.output")}
        event={props.row.output}
        calls={props.calls}
        nothing={t(isAtWork() ? "tool.nothingYet" : "tool.nothing")}
      />
    </ToolCall>
  );
}

interface SideProps {
  label: string;
  /** The event with the text, if there is one. */
  event: number | null;
  calls: ToolCalls;
  /** What stands in the place of a text without any character. */
  nothing?: string;
}

/** The input or the output of a tool. */
function Side(props: SideProps) {
  const found = () => (props.event === null ? NOTHING : props.calls.text(props.event));
  return (
    <View class="gap-1 border-t border-border px-3 py-2">
      <Text class="text-xs font-medium text-muted-foreground">{props.label}</Text>
      <If when={found()}>
        {(text) => (
          <If
            when={text().problem}
            else={
              <Shown
                text={text()}
                nothing={props.nothing}
                onCopyAll={() => void copy(props.calls, props.event)}
              />
            }
          >
            {(problem) => (
              <Unreadable
                problem={problem()}
                onTryAgain={() => props.event !== null && void props.calls.load(props.event)}
              />
            )}
          </If>
        )}
      </If>
    </View>
  );
}

const NOTHING: ToolText = { text: "", end: "", missing: 0, problem: null };

async function copy(calls: ToolCalls, event: number | null) {
  const text = event === null ? undefined : await calls.whole(event);
  if (text === undefined) return;
  if ((await Clipboard.writeText(text)) === "failed") await tellFailure(t("tool.notCopied"));
}

/** The text, or its beginning and its end with a gap between them. */
function Shown(props: { text: ToolText; nothing?: string; onCopyAll: () => void }) {
  return (
    <If
      when={props.text.text}
      else={<Text class="text-xs text-muted-foreground">{props.nothing ?? ""}</Text>}
    >
      <Text class="select-text font-mono text-xs text-foreground">{props.text.text}</Text>
      <If when={props.text.missing > 0}>
        <View class="flex-row items-center gap-3 py-1">
          <Text class="text-xs text-muted-foreground">
            {t("tool.missing", { size: size(props.text.missing) })}
          </Text>
          <Button
            label={t("tool.copyAll")}
            variant="outline"
            size="small"
            onPress={props.onCopyAll}
          />
        </View>
        <Text class="select-text font-mono text-xs text-foreground">{props.text.end}</Text>
      </If>
    </If>
  );
}
