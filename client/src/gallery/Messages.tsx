import { X } from "lucide";
import { signal, View } from "nsh";
import type { JSX } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "../ui/button";
import { DecisionNote } from "../ui/decision-note";
import { Message } from "../ui/message";
import { ToolCall, ToolText } from "../ui/tool-call";
import type { ToolStatus } from "../ui/tool-call";
import { Section } from "./Section";

export function Messages() {
  return (
    <Section title={t("gallery.messages.title")}>
      <View class="w-full max-w-xl gap-3">
        <Message
          from="you"
          name={t("gallery.messages.you")}
          text={t("gallery.messages.question")}
        />
        <ToolExample
          name={t("gallery.messages.read")}
          summary={t("gallery.messages.readSummary")}
          status="running"
        >
          <ToolText text={t("gallery.messages.nothingYet")} />
        </ToolExample>
        <ToolExample
          name={t("gallery.messages.test")}
          summary={t("gallery.messages.testSummary")}
          status="done"
        >
          <ToolText text={t("gallery.messages.output")} />
        </ToolExample>
        <ToolExample name={t("gallery.messages.build")} status="failed">
          <ToolText text={t("gallery.messages.buildError")} />
        </ToolExample>
        <ToolExample
          name={t("gallery.messages.install")}
          summary={t("gallery.messages.npm")}
          status="refused"
          notesSayMore
          notes={<DecisionNote icon={X} text={t("gallery.messages.refusal")} />}
        >
          <ToolText text={t("gallery.messages.nothingYet")} />
        </ToolExample>
        <ToolExample
          name={t("gallery.messages.install")}
          summary={t("gallery.messages.pnpm")}
          status="waiting"
        >
          <ToolText text={t("gallery.messages.nothingYet")} />
        </ToolExample>
        <ToolExample name={t("gallery.messages.deploy")} status="stopped">
          <ToolText text={t("gallery.messages.deployOutput")} />
        </ToolExample>
        <Message
          from="agent"
          name={t("gallery.messages.agent")}
          text={t("gallery.messages.answer")}
        />
        <Reply />
      </View>
    </Section>
  );
}

/** A reply that is still arriving, until its button says it is finished. */
function Reply() {
  const streaming = signal(true);
  return (
    <View class="gap-2">
      <Message
        from="agent"
        name={t("gallery.messages.codex")}
        text={t("gallery.messages.partial")}
        streaming={streaming()}
      />
      <Button
        label={t("gallery.messages.finish")}
        variant="outline"
        class="self-start"
        onPress={() => streaming.set(false)}
      />
    </View>
  );
}

/** A tool call whose open state the gallery keeps, as a screen does. */
function ToolExample(props: {
  name: string;
  summary?: string;
  status: ToolStatus;
  notes?: JSX.Element;
  notesSayMore?: boolean;
  children: JSX.Element;
}) {
  const open = signal(false);
  return (
    <ToolCall
      name={props.name}
      summary={props.summary}
      status={props.status}
      notes={props.notes}
      notesSayMore={props.notesSayMore}
      open={open()}
      onOpenChange={(next) => open.set(next)}
    >
      {props.children}
    </ToolCall>
  );
}
