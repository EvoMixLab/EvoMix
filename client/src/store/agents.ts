import { signal, untracked } from "nsh";
import type { Accessor } from "nsh";
import { Host } from "evomix-native";
import type { AgentKind, AgentsAnswer, ModelsAnswer } from "evomix-native";

const found = signal<AgentsAnswer | undefined>(undefined);
const told = signal<ReadonlyMap<AgentKind, ModelsAnswer>>(new Map());
let isLooking = false;

/** Undefined while EvoMix looks for them. */
export const agents: Accessor<AgentsAnswer | undefined> = found;

/** Looks for the agents, with the variables that the person's shell has now. */
export async function lookForAgents() {
  if (isLooking) return;
  isLooking = true;
  try {
    found.set(undefined);
    told.set(new Map());
    found.set(await Host.agents());
  } finally {
    isLooking = false;
  }
}

/** The models of this agent. Undefined until it has told them. */
export const models = (agent: AgentKind) => told().get(agent);

/** Asks the agent for its models, if it has not told them yet. */
export async function loadModels(agent: AgentKind) {
  const known = untracked(told);
  if (known.get(agent)?.problem === null) return;
  told.set(new Map([...known].filter(([other]) => other !== agent)));
  const answer = await Host.models(agent);
  told.update((others) => new Map(others).set(agent, answer));
}
