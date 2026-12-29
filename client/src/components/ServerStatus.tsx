import { announce, cleanup, effect, lifecycle, locale, resource, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Server } from "evomix-native";

const PAUSE = 5_000;

/** Asks the server again and again how it is, for as long as the window can be seen. */
export function ServerStatus(props: { address: string | null }) {
  const visible = () => lifecycle() !== "background";
  const answer = resource(
    () => visible() && props.address,
    async (address) => ({ address, status: await Server.check(address) }),
  );
  effect(() => {
    if (!visible() || !props.address || answer.loading()) return;
    const timer = setTimeout(answer.refetch, PAUSE);
    cleanup(() => clearTimeout(timer));
  });
  // The last answer can be about the address before this one.
  const status = () => (answer()?.address === props.address ? answer()?.status : undefined);

  const text = () => {
    if (!props.address) return t("server.noAddress");
    const current = status();
    if (!current) return t("server.checking");
    const services = new Intl.ListFormat(locale()).format(current.unreachable);
    return t(`server.${current.state}`, { services });
  };
  const reason = () => {
    const why = status()?.reason;
    return why ? `\n${why}` : "";
  };
  // nsh 0.11.1 on macOS says a changed label of a live region, not a changed text, so the app does.
  let said: string | undefined;
  effect(() => {
    const message = text() + reason();
    if (said !== undefined && said !== message) announce(message);
    said = message;
  });

  return (
    <View testID="server-status">
      <Text class="text-center text-sm text-foreground">
        {text()}
        <Text class="text-muted-foreground">{reason()}</Text>
      </Text>
    </View>
  );
}
