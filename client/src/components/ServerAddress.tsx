import { signal } from "nsh";
import { t } from "nsh/i18n";
import { Server } from "evomix-native";
import { saveServerAddress } from "../store/server-address";
import { Button } from "../ui/button";
import { TextField } from "../ui/text-field";

export function ServerAddress(props: { address: string | null }) {
  const draft = signal(props.address ?? "");
  const problem = signal<"invalidAddress" | "storageFull" | null>(null);

  async function save() {
    const address = Server.parseAddress(draft());
    problem.set(address === null ? "invalidAddress" : null);
    if (address === null) return;
    draft.set(address);
    await saveServerAddress(address).catch(() => problem.set("storageFull"));
  }

  const error = () => {
    const name = problem();
    return name === null ? null : t(`server.${name}`);
  };

  return (
    <TextField
      class="w-96"
      label={t("server.address")}
      value={draft()}
      onChange={(value) => draft.set(value)}
      onSubmit={save}
      keyboardType="url"
      autoCapitalize="none"
      autoCorrect={false}
      error={error()}
      trailing={<Button label={t("server.save")} onPress={save} />}
    />
  );
}
