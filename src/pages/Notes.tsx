// The notes page: renders the notes snapshot wholesale and forwards
// intents. It holds no domain state and derives nothing — totals,
// word counts and pending delivery arrive precomputed in the snapshot
// (see src/services/), and removal is a core decision via intent.
//
// Reactivity (NSH model): component bodies run once, so every signal
// read lives in a JSX binding position (`notesView()` inside `of={…}`
// and text children), never in a body-level `const` — a body read is a
// one‑time snapshot that would never update (CI proved this the hard
// way: the note committed in core but the screen stayed stale).

import { Text, View } from "nsh";
import { addNote, notesView, removeNote } from "../services/native";

export function Notes() {
  return (
    <View class="flex-1 gap-3 bg-background p-4">
      <Text class="text-xl font-semibold text-foreground">Notes</Text>
      {notesView()?.section === "notes" ? (
        <Text class="text-muted-foreground">
          {notesView()?.totalWords} words · {notesView()?.pendingDelivery} pending delivery
        </Text>
      ) : (
        <Text class="text-muted-foreground">No notes yet</Text>
      )}
      <Each of={notesView()?.items ?? []} key={(note) => note.id}>
        {(note) => (
          <View class="gap-1 rounded-(--radius) border border-border p-3">
            <Text
              class="font-semibold text-foreground"
              onPress={() => removeNote(note().id)}
            >
              {note().title}
            </Text>
            <Text class="text-muted-foreground">{note().body}</Text>
            <Text class="text-muted-foreground">{note().wordCount} words</Text>
          </View>
        )}
      </Each>
      <View
        role="button"
        class="items-center rounded-(--radius) bg-primary px-5 py-3 active:bg-primary/90"
        onPress={() => {
          void addNote("Starter note", "Written through the generic intent surface.");
        }}
      >
        <Text class="text-primary-foreground">Add starter note</Text>
      </View>
    </View>
  );
}
