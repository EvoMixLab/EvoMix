import { announce, effect, View } from "nsh";
import { t } from "nsh/i18n";
import type { AgentKind, Problem } from "evomix-native";
import { Unreadable } from "../components/Unreadable";
import type { Asked } from "../store/requests";
import { Button } from "../ui/button";
import { Notice } from "../ui/notice";
import { Scrolled } from "../ui/scrolled";
import type { Answers } from "./answering";
import { Decisions, ROW } from "./Decisions";
import { Offers } from "./Offers";
import { asker, refusalHint } from "./panel-text";
import { ReasonField } from "./ReasonField";

export interface RequestFootProps {
  asked: Asked;
  answers: Answers;
  agent: AgentKind;
  /** The folder of the session. */
  folder: string;
  /** Whether a message of the person waits for the agent. */
  hasMessage: boolean;
  isStopping: boolean;
  onStop: () => void;
}

/** The answer of the person: what to allow and the buttons, or the field for a reason. */
export function RequestFoot(props: RequestFootProps) {
  const { asked, answers } = props;
  // Once a part of it is there, only the whole can be missing.
  const readAgain = () => void asked.read(asked.content() !== undefined);
  const why = ({ code, reason }: Problem) =>
    code === "tooLong"
      ? t("refusal.tooLong", { agent: t(`agents.${props.agent}`) })
      : (reason ?? undefined);
  return (
    <>
      <If when={asked.gap()}>
        {(problem) => (
          <View class="shrink-0 px-4 pb-3">
            <Unreadable problem={problem()} onTryAgain={readAgain} />
          </View>
        )}
      </If>
      <If when={asked.failure()}>
        {(problem) => <NotSent why={why(problem())} />}
      </If>
      <If when={asked.content()?.topic === "terminal"} else={<Answer {...props} />}>
        <View class={`${ROW} border-t border-border`}>
          <Button
            label={t("ui.stop")}
            variant="outline"
            tooltip={t("session.stopHint")}
            paused={!answers.isOn()}
            loading={props.isStopping}
            onPress={props.onStop}
          />
        </View>
      </If>
    </>
  );
}

/** The buttons, or the field for a reason in their place. */
function Answer(props: RequestFootProps) {
  const { asked, answers } = props;
  // A reason also comes back with its request, when somebody may be writing in the composer.
  let hasJustOpened = false;
  const writeReason = () => {
    hasJustOpened = true;
    asked.writeReason();
  };
  return (
    <If
      when={asked.reason() !== null}
      else={<Buttons {...props} onWriteReason={writeReason} />}
    >
      <Reason
        asked={asked}
        answers={answers}
        agent={props.agent}
        takesFocus={hasJustOpened}
      />
    </If>
  );
}

function NotSent(props: { why?: string }) {
  effect(() => announce(t("panel.notSent")));
  return (
    <View class="shrink-0 px-4 pb-3">
      <Notice tone="destructive" title={t("panel.notSent")} text={props.why} />
    </View>
  );
}

function Buttons(props: RequestFootProps & { onWriteReason: () => void }) {
  const { asked, answers } = props;
  const agent = () => t(`agents.${props.agent}`);
  const hint = () => {
    const content = asked.content();
    return content && refusalHint(content, agent(), props.hasMessage);
  };
  return (
    <>
      <If when={asked.content()?.offers.length ? asked.content() : null}>
        {(content) => (
          <Scrolled shrink={1} class="border-t border-border" contentClass="px-4 pt-3">
            <Offers
              asked={asked}
              request={content()}
              agent={agent()}
              folder={props.folder}
              isOn={answers.isOn()}
            />
          </Scrolled>
        )}
      </If>
      <Decisions
        class={asked.content()?.offers.length ? "" : "border-t border-border"}
        refusals={asked.content()?.refusals}
        isPlan={asked.content()?.topic === "plan"}
        agent={agent()}
        allow={answers.allowLabel()}
        hint={hint()}
        isOn={answers.isOn()}
        onAllow={() => answers.allow()}
        onRefuse={() => answers.refuse()}
        onLetGoOn={answers.letGoOn}
        onWriteReason={props.onWriteReason}
      />
    </>
  );
}

interface ReasonProps extends Pick<RequestFootProps, "asked" | "answers" | "agent"> {
  takesFocus: boolean;
}

function Reason(props: ReasonProps) {
  const { asked, answers } = props;
  const agent = () => t(`agents.${props.agent}`);
  const who = () => {
    const content = asked.content();
    return content ? asker(content, agent()) : agent();
  };
  // Codex takes no reasons, so the host sends it as a message.
  const help = () =>
    props.agent === "codex"
      ? t("panel.asMessage", { agent: agent() })
      : t("panel.asReason", { who: who() });
  const label = () =>
    asked.content()?.topic === "plan" ? t("panel.change") : t("panel.instead", { who: who() });
  return (
    <ReasonField
      label={label()}
      help={help()}
      send={answers.sendLabel()}
      value={asked.reason() ?? ""}
      isOn={answers.isOn()}
      takesFocus={props.takesFocus}
      onChange={(reason) => asked.reason.set(reason)}
      onBack={answers.goBack}
      onSend={answers.sendReason}
    />
  );
}
