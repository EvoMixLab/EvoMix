/** Attachments that the gallery does not show and the tests need. */
import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { AttachmentTile } from "./attachment-tile";
import { Button } from "./button";
import { PictureDialog } from "./picture-dialog";
import { TextField } from "./text-field";

const NAMES = {
  word: `${"x".repeat(200)}.txt`,
  words: "Requirements for the new web shop.pdf",
  wide: "\u{8981}\u{6c42}".repeat(15),
  persian: "درخواست‌های فروشگاه اینترنتی جدید.pdf",
  family: `Holiday with ${"👨‍👩‍👧‍👦".repeat(3)}`,
  short: "a.c",
};

mount(() => (
  <Window id="main">
    <View class="flex-1 items-start gap-2 bg-background p-4">
      <Each of={Object.entries(NAMES)}>
        {(entry) => (
          <View testID={entry()[0]}>
            <AttachmentTile
              name={entry()[1]}
              about="PDF, 2.4 MB"
              onOpen={() => {}}
              onRemove={() => {}}
            />
          </View>
        )}
      </Each>
      <Changing />
      <Vanishing />
      <OnePicture />
    </View>
  </Window>
));

/** A tile that gets another picture, as the row of a list does. */
function Changing() {
  const picture = signal("file:///gone/a.png");
  return (
    <View class="flex-row gap-2">
      <AttachmentTile name="a.png" about="PNG, 1 MB" picture={picture()} onOpen={() => {}} />
      <Button label="Another picture" onPress={() => picture.set("file:///there/b.png")} />
    </View>
  );
}

/** A tile that is gone when it is taken out, and leaves the focus to nobody. */
function Vanishing() {
  const removed = signal(0);
  return (
    <View class="flex-row gap-2">
      <If when={removed() === 0}>
        <AttachmentTile
          name="only.txt"
          about="TXT, 1 KB"
          onOpen={() => {}}
          onRemove={() => removed.set(removed() + 1)}
        />
      </If>
      <Text class="text-foreground">{`Removed ${removed()} times`}</Text>
    </View>
  );
}

function OnePicture() {
  const shown = signal<number | null>(null);
  const answer = signal("");
  return (
    <>
      <TextField label="Before" value="" onChange={() => {}} />
      <Button label="Show one" onPress={() => shown.set(0)} />
      <Text class="text-foreground">{answer()}</Text>
      <PictureDialog
        pictures={[{ name: "one.png", picture: "file:///there/one.png" }]}
        shown={shown()}
        onShow={(next) => {
          answer.set(next === null ? "closed" : `showing ${next}`);
          shown.set(next);
        }}
        actions={<Button label="Close" onPress={() => shown.set(null)} />}
      />
    </>
  );
}
