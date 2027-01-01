// The notes page: renders the notes snapshot wholesale and forwards
// intents. It holds no domain state and derives nothing — totals,
// word counts and pending delivery arrive precomputed in the snapshot
// (see src/services/), and removal is a core decision via intent.
//
// NOTE: unverified until `nsh check` runs on a CLI machine (see
// src/services/native.ts).

// `Each` is a global JSX intrinsic (as in NSH's counter example), not
// an `nsh` module export — CI's `nsh check` proved it (TS2305).
import { Text, View } from "nsh";
import { addNote, notesView, removeNote } from "../services/native";

export function Notes() {
  const view = notesView();
  const items = view?.section === "notes" ? view.items : [];
  return (
    <View class="flex-1 gap-3 bg-background p-4">
      <Text class="text-xl font-semibold text-foreground">Notes</Text>
      {view?.section === "notes" ? (
        <Text class="text-muted-foreground">
          {view.totalWords} words · {view.pendingDelivery} pending delivery
        </Text>
      ) : (
        <Text class="text-muted-foreground">No notes yet</Text>
      )}
      <Each of={items} key={(note) => note.id}>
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
