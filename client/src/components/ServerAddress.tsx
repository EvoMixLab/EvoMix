import { signal, Text, View } from "nsh";
import { Button, Input } from "nsh/base";
import { t } from "nsh/i18n";
import { Server } from "evomix-native";
import { saveServerAddress } from "../store/server-address";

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

  return (
    <View class="w-80 gap-2">
      <Text class="text-foreground">{t("server.address")}</Text>
      <View class="flex-row gap-2">
        <Input
          class="flex-1 rounded-md border border-input px-3 py-2 text-foreground"
          accessibilityLabel={t("server.address")}
          autoCapitalize="none"
          autoCorrect={false}
          keyboardType="url"
          value={draft()}
          onChange={({ value }) => draft.set(value)}
          onSubmit={save}
        />
        <Button class="justify-center rounded-md bg-primary px-3" onPress={save}>
          <Text class="text-primary-foreground">{t("server.save")}</Text>
        </Button>
      </View>
      <If when={problem()}>
        {(name) => (
          <Text role="alert" class="text-destructive">
            {t(`server.${name()}`)}
          </Text>
        )}
      </If>
    </View>
  );
}
