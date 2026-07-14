import { lazy, Suspense } from "react";
import { FolderPlus } from "lucide-react";
import { EmptyState } from "./EmptyState";
import { RepoCache } from "./RepoCache";
import { TextModeToggle } from "./TextModeToggle";
import { sectionById } from "../nav/sections";
import { useUiStore } from "../store/uiStore";
import { useProjectStore } from "../store/projectStore";

// Pane code is loaded on first visit. This keeps startup focused on the shell
// and prevents the Markdown/study/planning feature trees becoming one oversized
// WebView bundle.
const SettingsView = lazy(() => import("./SettingsView").then((m) => ({ default: m.SettingsView })));
const PlanPane = lazy(() => import("./PlanPane").then((m) => ({ default: m.PlanPane })));
const StatePane = lazy(() => import("./StatePane").then((m) => ({ default: m.StatePane })));
const UnderstandHub = lazy(() => import("./UnderstandHub").then((m) => ({ default: m.UnderstandHub })));
const GrillPane = lazy(() => import("./GrillPane").then((m) => ({ default: m.GrillPane })));
const ChatPane = lazy(() => import("./ChatPane").then((m) => ({ default: m.ChatPane })));
const DecisionsPane = lazy(() => import("./DecisionsPane").then((m) => ({ default: m.DecisionsPane })));
const StackPane = lazy(() => import("./StackPane").then((m) => ({ default: m.StackPane })));
const InboxPane = lazy(() => import("./InboxPane").then((m) => ({ default: m.InboxPane })));
const PalettePane = lazy(() => import("./PalettePane").then((m) => ({ default: m.PalettePane })));
const LearningShell = lazy(() => import("./learning/LearningShell").then((m) => ({ default: m.LearningShell })));

interface Props {
  onNewProject: () => void;
}

/** Main content area: the first-run prompt when no project exists, otherwise the
 *  active section from the nav (a project pane, the Settings pane, the Learn
 *  coming-soon stub, or a clean empty state). */
export function MainPane({ onNewProject }: Props) {
  const activeSectionId = useUiStore((s) => s.activeSection);
  const appMode = useUiStore((s) => s.appMode);
  const projects = useProjectStore((s) => s.projects);
  const activeId = useProjectStore((s) => s.activeProjectId);
  const active = projects.find((p) => p.id === activeId) ?? null;
  const section = sectionById(activeSectionId);

  // Learning mode is a separate top-level shell (its own subjects + nav),
  // unrelated to code projects.
  if (appMode === "learning") {
    return (
      <div className="flex h-full flex-col">
        <div className="flex-1 overflow-auto">
          <Suspense fallback={<PaneLoading />}>
            <LearningShell />
          </Suspense>
        </div>
      </div>
    );
  }

  // No project: only Settings and the Palette planner are reachable; everything
  // else invites creating one.
  if (!active && section.id !== "settings" && section.id !== "palette") {
    return (
      <div className="flex h-full flex-col">
        <EmptyState
          icon={FolderPlus}
          title="Create your first project"
          body="Review Helper helps you plan and understand what you're building. Start with a project — a new build or an imported repo."
          action={
            <button
              onClick={onNewProject}
              className="rounded-lg bg-accent px-4 py-2 text-sm font-medium text-accent-fg hover:bg-accent-hover"
            >
              New project
            </button>
          }
        />
      </div>
    );
  }

  return (
    <div className="flex h-full flex-col">
      <header className="flex items-center justify-between gap-3 border-b border-border px-6 py-4">
        <div>
          <p className="text-xs uppercase tracking-wide text-fg-subtle">
            {active ? active.name : "Review Helper"}
          </p>
          <h1 className="text-lg font-semibold text-fg">{section.label}</h1>
        </div>
        <div className="flex items-center gap-3">
          <TextModeToggle />
          {active?.github_repo_url && <RepoCache project={active} />}
        </div>
      </header>
      {/* Keyed by project so no pane-local state (sync previews, drafts, banners)
          can ever survive a project switch. */}
      <div className="flex-1 overflow-auto" key={active?.id ?? "none"}>
        <Suspense fallback={<PaneLoading />}>
          {section.id === "palette" ? (
            <PalettePane />
          ) : section.id === "settings" ? (
            <SettingsView />
          ) : section.id === "overview" && active ? (
            <StatePane project={active} />
          ) : section.id === "understand" && active ? (
            <UnderstandHub project={active} />
          ) : section.id === "grill" && active ? (
            <GrillPane project={active} />
          ) : section.id === "chat" && active ? (
            <ChatPane project={active} />
          ) : section.id === "decisions" && active ? (
            <DecisionsPane project={active} />
          ) : section.id === "stack" && active ? (
            <StackPane project={active} />
          ) : section.id === "inbox" && active ? (
            <InboxPane project={active} />
          ) : section.id === "plan" && active ? (
            <PlanPane project={active} />
          ) : (
            <EmptyState icon={section.icon} title={section.emptyTitle} body={section.emptyBody} />
          )}
        </Suspense>
      </div>
    </div>
  );
}

function PaneLoading() {
  return (
    <div className="flex min-h-48 items-center justify-center p-8 text-sm text-fg-subtle" role="status">
      Loading section…
    </div>
  );
}
