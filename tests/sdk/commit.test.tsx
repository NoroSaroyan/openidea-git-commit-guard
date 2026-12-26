// Use the packaged plugin's contributions, Git selection and redacted results.
import { readFileSync } from "node:fs";
import { afterEach, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { maybeCommitService, useCommitCheckProviders, useMenuSlotItems } from "@/workbench/contributions";
import { InputDialogsHost, pickItems } from "@/workbench/inputDialogs";
import { contributedCheckProblems, installDraftRevision, provideCommit } from "@/features/vcs/commitSelection";
import { commitChanges } from "@/features/vcs/changeOps";
import { getAction } from "@/platform/actions";
import { CommitMessageField, commitLabel } from "@/features/vcs/CommitView";
import { useCommit } from "@/features/vcs/commitStore";
import { useVcs } from "@/features/vcs/store";
import { createMemoryPluginsBackend, setPluginsBackend } from "../backend";
import { defineBuiltinUiPoints } from "../points";
import { localizeContributions, pickCatalogTag } from "../pluginText";
import { pluginIconName } from "../pluginIcon";
import { clearUiContributions, syncUiContributions } from "../projection";
import { usePlugins } from "../store";

// Exercise the real Commit workflow up to its final Git IPC call.
const commit = vi.hoisted(() => vi.fn());
vi.mock("@/platform/ipc", async (importOriginal) => {
  const real = await importOriginal<typeof import("@/platform/ipc")>();
  const ok = (data: unknown) => Promise.resolve({ status: "ok" as const, data });
  return {
    ...real,
    isTauri: () => false,
    call: async (p: Promise<{ status: "ok"; data: unknown }>) => (await p).data,
    commands: { ...real.commands, vcsCommit: commit.mockImplementation(() => ok("test-commit")),
      vcsConfigGet: () => ok("configured") },
  };
});

const root = process.env.GUARD_ROOT;
const fixture = JSON.parse(readFileSync(`${root}/dist/window-fixture.json`, "utf8"));
const { id, commands, menus, checks, problems, selection, icon, locales, settings, zh } = fixture;
const assets: [string, string][] = fixture.assets;
const name = "Git Commit Guard";
const action = `plugin.${id}.review`;
let stop = () => {};

async function setup() {
  const base = createMemoryPluginsBackend();
  const runCommand = vi.fn(async () => null);
  const commitChecks = vi.fn(async () => [{ pluginId: id, check: "guard", title: name, problems, error: null }]);
  const plugin = { ...(await base.list()).plugins[0]!, id, name, icon, hasCode: true,
    enabled: true, status: "inactive" as const, capabilities: [], version: "0.1.0" };
  setPluginsBackend({ ...base, runCommand, commitChecks,
    assets: async (_id, key) => assets.filter(([id]) => id.startsWith(key)) });
  const items = [...commands, ...menus, ...checks];
  const { root, options: { stage } } = selection.repositories[0];
  useVcs.setState({ available: true, root, repo: root, roots: [root], kinds: { [root]: "git" },
    status: stage.map((path: string) => ({ path, relPath: path.slice(root.length + 1), staged: null,
      unstaged: "modified" as const, renamedFrom: null })) });
  useCommit.setState({ message: "Add integration tests", amend: false, checks: new Map(), checkResult: null });
  usePlugins.setState({ plugins: [plugin], ui: items });
  stop = defineBuiltinUiPoints();
  syncUiContributions(items, [plugin]);
  return { runCommand, commitChecks };
}

function showMessage() {
  const runner = { emptyError: false, clearEmptyError: vi.fn(), canCommit: true, canPush: true, run: vi.fn(async () => {}) };
  return render(<CommitMessageField runner={runner} />);
}

afterEach(() => {
  vi.clearAllMocks();
  cleanup();
  clearUiContributions();
  stop();
  usePlugins.setState({ plugins: [], ui: [] });
  setPluginsBackend(null);
});

it("requests Save All before the manual review and only includes checked paths", async () => {
  await setup();
  const stopCommit = provideCommit();
  const saveAll = vi.fn(async () => {});
  const services = await import("@/workbench/contributions");
  const editor = vi.spyOn(services, "maybeEditorService").mockReturnValue({ saveAll } as never);
  const { options: { stage } } = selection.repositories[0];
  try {
    useCommit.setState({ checks: new Map([[stage[0], "none"]]) });
    const snapshot = await maybeCommitService()!.selection();
    expect(saveAll).toHaveBeenCalledTimes(1);
    expect(snapshot?.repositories[0]?.options.stage).toEqual([stage[1]]);
    expect(commit).not.toHaveBeenCalled();
  } finally {
    editor.mockRestore();
    stopCommit();
  }
});

it("places a single review action in Commit and Tools before activation", async () => {
  const { runCommand } = await setup();
  for (const slot of ["commitMessage", "pluginTools"]) {
    expect(useMenuSlotItems.getState().slots[slot]).toContainEqual(expect.objectContaining({ action }));
  }
  showMessage();
  const shield = pluginIconName(id, { light: assets[0]![1], dark: null });
  await waitFor(() => expect(getAction(action)?.icon).toBe(shield));
  fireEvent.click(screen.getByRole("button", { name: /Git Commit Guard: Check Selected Changes/ }));
  expect(runCommand).toHaveBeenCalledWith(id, "review", null, null, []);
});

it("localizes the archived toolbar command and all project settings", () => {
  expect(pickCatalogTag(locales[0].decl.tags, "zh-CN")).toBe("zh");
  const catalog = JSON.parse(zh[0][1]);
  const translated = localizeContributions([...commands, ...settings], { [id]: catalog });
  expect(translated[0]!.decl).toMatchObject({ title: "Git Commit Guard：检查已选更改" });
  for (const {title, description} of settings[0].decl.properties) {
    expect(catalog[title]).toMatch(/\p{Script=Han}/u);
    expect(catalog[description]).toMatch(/\p{Script=Han}/u);
  }
});

it.each(["picker", "pickerZh"])("filters the native %s by file and returns the original key on Enter", async variant => {
  const { title, items } = fixture[variant];
  render(<InputDialogsHost />);
  let choice!: Promise<string[] | null>;
  act(() => {
    choice = pickItems({ title, items, verbatim: true, filter: true, multiple: false });
  });
  const field = screen.getByRole("textbox", { name: title });
  expect(screen.getAllByRole("option")).toHaveLength(4);
  expect(screen.getByRole("listbox").textContent).not.toContain("synthetic-private-value");
  fireEvent.change(field, { target: { value: "main.py" } });
  expect(screen.getByRole("option").textContent).toContain("main.py:2");
  fireEvent.keyDown(field, { key: "Enter", code: "Enter" });
  await expect(choice).resolves.toEqual(["3"]);
});

it("blocks the first commit and honors Commit Anyway only for the reviewed draft", async () => {
  const { commitChecks } = await setup();
  const stopRevision = installDraftRevision();
  const stopCommit = provideCommit();
  const { root, options: { stage } } = selection.repositories[0];
  try {
    expect(await commitChanges()).toBeUndefined();
    expect(commit).not.toHaveBeenCalled();
    expect(commitChecks).toHaveBeenCalledWith(
      expect.objectContaining({ repositories: [{ root, options: expect.objectContaining({ stage }) }] }),
      [{ pluginId: id, check: "guard" }],
    );
    expect(useCommit.getState().checkResult).toMatchObject({
      blocked: true, problems: [{ details: { label: ".env:1" } }, { details: { label: "spec.ts:1" } }],
    });
    useCommit.setState({ message: "Add integration tests and setup" });
    expect(await commitChanges()).toBeUndefined();
    expect(commitChecks).toHaveBeenCalledTimes(2);
    expect(commit).not.toHaveBeenCalled();
    expect(await commitChanges()).toEqual([{ repo: root, id: "test-commit" }]);
    expect(commitChecks).toHaveBeenCalledTimes(2);
    expect(commit).toHaveBeenCalledTimes(1);
  } finally {
    stopCommit();
    stopRevision();
  }
});

it("enables the installed check, presents problem links and drops it on disable", async () => {
  const { commitChecks } = await setup();
  const list = () => useCommitCheckProviders.getState().providers.flatMap(p => p.checks());
  expect(list()).toEqual([{ key: `${id}/guard`, title: name }]);
  const items = await contributedCheckProblems(selection);
  expect(commitChecks).toHaveBeenCalledWith(selection, [{ pluginId: id, check: "guard" }]);
  expect(items.map(i => i.details?.label)).toEqual([".env:1", "spec.ts:1"]);
  expect(items[1]?.text).toContain("focused test");
  useCommit.setState({ checkResult: { problems: items, blocked: true } });
  const { unmount } = showMessage();
  const review = screen.getByRole("alert");
  expect(review.textContent).toContain("Git Commit Guard");
  expect(review.textContent).toContain("focused test");
  expect(screen.getByRole("button", {name: "spec.ts:1"})).toBeTruthy();
  expect(screen.getByRole("button", {name: ".env:1"})).toBeTruthy();
  expect(commitLabel(false, true)).toBe("Commit Anyway");
  unmount();
  syncUiContributions([], []);
  expect(list()).toEqual([]);
  expect(await contributedCheckProblems(selection)).toEqual([]);
  expect(commitChecks).toHaveBeenCalledTimes(1);
});
