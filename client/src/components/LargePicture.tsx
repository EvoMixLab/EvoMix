import { t } from "nsh/i18n";
import { finderPaths } from "../attachments";
import { showFirstInFinder } from "../reveal";
import type { OpenConversation } from "../store/conversation";
import { Button } from "../ui/button";
import { PictureDialog } from "../ui/picture-dialog";

/** The picture that a person opened large, with the other pictures of its message. */
export function LargePicture(props: { conversation: OpenConversation }) {
  const large = () => props.conversation.large();
  const shown = () => large().pictures.find((picture) => picture.id === large().shown);
  const showInFinder = () => {
    const picture = shown();
    if (picture) void showFirstInFinder(finderPaths(picture));
  };
  return (
    <PictureDialog
      pictures={large().pictures.map((picture) => ({
        id: picture.id,
        name: picture.name,
        picture: picture.copy,
      }))}
      shown={large().shown}
      onShow={(next) => props.conversation.showLarge(next)}
      actions={
        <>
          <Button label={t("finder.show")} variant="outline" onPress={showInFinder} />
          <Button label={t("ui.close")} onPress={() => props.conversation.showLarge(null)} />
        </>
      }
    />
  );
}
