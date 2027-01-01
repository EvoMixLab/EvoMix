import { computed, lifecycle, signal, untracked } from "nsh";
import { t } from "nsh/i18n";
import type { Answer, SessionSummary } from "evomix-native";
import { hasLasted } from "../patience";
import { isCovered, offerDecision } from "../store/requests";
import type { Asked, OpenRequests } from "../store/requests";
import { isStopping } from "../store/sessions";

export type Answers = ReturnType<typeof useAnswers>;

export interface Answering {
  asked: Asked;
  requests: OpenRequests;
  session: () => SessionSummary;
  /** Whether a large picture stands in front of the request. */
  isBehindPicture: () => boolean;
  /** Gives the focus to the next request, or to the composer if there is none. */
  passFocus: () => void;
  focusComposer: () => void;
}

const YES: Answer = { kind: "allow", grants: [], reason: null, goesOn: false };
const NO: Answer = { kind: "refuse", grants: [], reason: null, goesOn: true };

/** What the buttons and the keys of a request do. */
export function useAnswers(props: Answering) {
  const { asked, requests, session, isBehindPicture, passFocus, focusComposer } = props;
  const isLaidOut = signal(false);
  const isInFront = () => lifecycle() === "active" && !isCovered() && !isBehindPicture();
  const isCalm = hasLasted(() => isLaidOut() && isInFront());
  // Refuse comes back to where Back was, and the field comes back with what was written in it. So a
  // press that comes twice would answer.
  const hasButtons = hasLasted(() => asked.reason() === null);
  const hasField = hasLasted(() => asked.reason() !== null);
  const isOn = computed(() => {
    const isInPlace = hasButtons() || hasField();
    return isCalm() && isInPlace && !isStopping(session().id);
  });
  const give = async (answer: Answer, hasKeys: boolean) => {
    if (!untracked(isOn) || !(await requests.answer(asked, answer))) return;
    // The agent waits for a message now.
    if (answer.kind === "refuse" && !answer.goesOn) focusComposer();
    else if (hasKeys) passFocus();
  };
  const allow = (hasKeys = false) =>
    void give({ ...YES, grants: [...untracked(asked.checked)] }, hasKeys);
  const refuse = (hasKeys = false) => {
    const endsTurn = Boolean(untracked(asked.content)?.refusals.endsTurn);
    void give({ ...NO, goesOn: !endsTurn }, hasKeys);
  };
  const sendReason = () => {
    const reason = untracked(asked.reason)?.trim();
    if (reason) void give({ ...NO, reason }, true);
  };
  const topic = () => asked.content()?.topic;
  const allowLabel = () => {
    if (topic() === "plan") return t("panel.approve");
    return asked.checked().length > 0 ? t("panel.allowSession") : t("panel.allowOnce");
  };
  const sendLabel = () => (topic() === "plan" ? t("ui.send") : t("panel.goOn"));
  const goBack = () => asked.leaveReason();

  const offer = offerDecision(() => {
    if (isBehindPicture()) return null;
    // Stopping does more than refusing, and has a key of its own.
    if (topic() === "terminal") return null;
    if (asked.reason() !== null) {
      const [send, back] = [sendLabel(), t("panel.back")];
      return { allow: send, refuse: back, onAllow: sendReason, onRefuse: goBack };
    }
    return {
      allow: allowLabel(),
      refuse: t("panel.refuse"),
      onAllow: () => allow(true),
      onRefuse: () => refuse(true),
    };
  });
  return {
    isOn,
    allowLabel,
    sendLabel,
    allow,
    refuse,
    letGoOn: () => void give(NO, false),
    sendReason,
    goBack,
    /** Everything that is asked is on the screen now. */
    laidOut: () => {
      isLaidOut.set(true);
      offer();
    },
  };
}
