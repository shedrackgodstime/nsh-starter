// The single TS-side importer of the ext specifier (app-native).
//
// Mirrors are seeded from real core snapshots and replaced wholesale
// whenever the adapter reports a new one — never edited locally, never
// reshaped (snapshots arrive page-ready from the core). Intent helpers
// forward to the generic execute(); they validate and decide nothing.
//
// NOTE: written against the generated app-native declarations by
// pattern; not yet verified with `nsh check` (no CLI in this
// environment). First check on a CLI machine may adjust tag/member
// spellings — the boundary shape should not change.

import { signal } from "nsh";
import { NativeApp, type SnapshotViewDto } from "app-native";

type TasksView = Extract<SnapshotViewDto, { section: "tasks" }>;
type NotesView = Extract<SnapshotViewDto, { section: "notes" }>;

export const nativeApp = new NativeApp();

/** Latest tasks snapshot (read-only mirror; written only by reports). */
export const tasksView = signal<TasksView | undefined>(undefined);
/** Latest notes snapshot (read-only mirror; written only by reports). */
export const notesView = signal<NotesView | undefined>(undefined);

let started = false;

/**
 * Subscribe first, then seed — never the other way round. Subscribing
 * replays the current snapshot synchronously; seeding afterwards
 * overwrites with the latest read. Between the two there is no gap
 * where a commit could publish to nobody and be missed (the replay
 * is accepted, not dropped: our seed is not synchronous with the
 * subscribe call, unlike UtmeLab's initial_* pattern).
 * App-lifetime subscriptions.
 */
export async function startNative(): Promise<void> {
  if (started) return;
  started = true;
  await nativeApp.initialize();
  nativeApp.on("tasks", (view) => {
    if (view.section === "tasks") tasksView.set(view);
  });
  nativeApp.on("notes", (view) => {
    if (view.section === "notes") notesView.set(view);
  });
  const tasks = nativeApp.snapshot("tasks");
  if (tasks.section === "tasks") tasksView.set(tasks);
  const notes = nativeApp.snapshot("notes");
  if (notes.section === "notes") notesView.set(notes);
}

// Intent helpers: forward only. Outcomes are the core's typed decisions.
export const addTask = (title: string) => nativeApp.execute({ kind: "addTask", title });
export const toggleTask = (id: number) => nativeApp.execute({ kind: "toggleTask", id });
export const removeTask = (id: number) => nativeApp.execute({ kind: "removeTask", id });
export const addNote = (title: string, body: string) =>
  nativeApp.execute({ kind: "addNote", title, body });
export const removeNote = (id: number) => nativeApp.execute({ kind: "removeNote", id });
export const syncNow = () => nativeApp.execute({ kind: "syncNow" });
