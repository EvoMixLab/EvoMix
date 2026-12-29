import { View } from "nsh";
import { serverAddress } from "../store/server-address";
import { ServerAddress } from "./ServerAddress";
import { ServerStatus } from "./ServerStatus";

export function ServerPanel() {
  return (
    <If when={serverAddress.state() === "ready"}>
      <View class="items-center gap-4">
        <ServerAddress address={serverAddress() ?? null} />
        <ServerStatus address={serverAddress() ?? null} />
      </View>
    </If>
  );
}
