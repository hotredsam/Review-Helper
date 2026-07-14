// @ts-nocheck
import { createRoot } from "react-dom/client";
import App from "../App";
import { useUiStore } from "../store/uiStore";
import { useLearningStore } from "../store/learningStore";
import { useThemeStore } from "../theme/themeStore";

/** Mount the full app shell with the requested section + theme active (mock data
 *  fills the stores via the installed Tauri mock). */
export function mount(pane: string, theme: string) {
  localStorage.setItem("rh.tour.seen", "1"); // skip the first-run tour
  useThemeStore.getState().setTheme(theme); // applies data-theme via the store subscription
  const text = new URLSearchParams(location.search).get("text");
  // Learning-mode aliases keep the one-off screenshot scripts and gallery in
  // sync. Detail variants pick representative subjects at each lifecycle stage.
  const learning = pane.startsWith("learning") || pane.startsWith("learn");
  const subjectId = pane.endsWith("-study") ? 1 : pane.endsWith("-plan") ? 2 : pane.endsWith("-intake") ? 3 : null;
  useLearningStore.setState({ selectedSubjectId: subjectId });
  useUiStore.setState({
    activeSection: learning ? "overview" : pane,
    appMode: learning ? "learning" : "code",
    sidebarCollapsed: false,
    textMode: text === "technical" ? "technical" : "easy",
  });
  createRoot(document.getElementById("root")!).render(<App />);
}
