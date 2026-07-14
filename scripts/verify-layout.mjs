// QA-only browser layout regression. Run with `npm run dev` already listening
// on port 1420. It verifies both the default and minimum supported window sizes.
import { chromium } from "playwright";
import { mkdir } from "node:fs/promises";

const base = "http://127.0.0.1:1420/preview.html";
const outputDir = process.argv[2] || "/tmp/review-helper-layout";
const panes = [
  "overview",
  "understand",
  "grill",
  "chat",
  "inbox",
  "stack",
  "decisions",
  "plan",
  "palette",
  "settings",
  "learn",
  "learn-intake",
  "learn-plan",
  "learn-study",
];
const viewports = [
  { width: 1200, height: 800, label: "default" },
  { width: 900, height: 640, label: "minimum" },
];

await mkdir(outputDir, { recursive: true });
const browser = await chromium.launch();
const failures = [];

for (const viewport of viewports) {
  const page = await browser.newPage({ viewport });
  let runtimeErrors = [];
  page.on("pageerror", (error) => runtimeErrors.push(String(error)));
  page.on("console", (message) => {
    if (message.type() === "error") runtimeErrors.push(message.text());
  });

  for (const pane of panes) {
    runtimeErrors = [];
    const url = `${base}?pane=${pane}&theme=light`;
    try {
      await page.goto(url, { waitUntil: "networkidle", timeout: 30_000 });
      await page.locator("aside").first().waitFor({ state: "visible", timeout: 10_000 });
      await page.waitForTimeout(300);

      const layout = await page.evaluate(() => {
        const tolerance = 2;
        const root = document.getElementById("root");
        const main = document.querySelector("main");
        const aside = document.querySelector("aside");
        const rootRect = root?.getBoundingClientRect();
        const mainRect = main?.getBoundingClientRect();
        const asideRect = aside?.getBoundingClientRect();
        const horizontalOverflows = Array.from(document.querySelectorAll(".overflow-auto"))
          .filter((element) => element.scrollWidth > element.clientWidth + tolerance)
          .map((element) => ({
            className: element.className,
            clientWidth: element.clientWidth,
            scrollWidth: element.scrollWidth,
          }));
        const unscrollableVertical = Array.from(document.querySelectorAll(".overflow-auto"))
          .filter((element) => element.scrollHeight > element.clientHeight + tolerance)
          .filter((element) => {
            const previous = element.scrollTop;
            element.scrollTop = element.scrollHeight;
            const moved = element.scrollTop > previous;
            element.scrollTop = previous;
            return !moved;
          })
          .map((element) => ({
            className: element.className,
            clientHeight: element.clientHeight,
            scrollHeight: element.scrollHeight,
          }));

        return {
          documentOverflowX: document.documentElement.scrollWidth > innerWidth + tolerance,
          documentOverflowY: document.documentElement.scrollHeight > innerHeight + tolerance,
          rootClipped:
            !rootRect ||
            rootRect.left < -tolerance ||
            rootRect.top < -tolerance ||
            rootRect.right > innerWidth + tolerance ||
            rootRect.bottom > innerHeight + tolerance,
          mainClipped:
            !mainRect ||
            mainRect.left < -tolerance ||
            mainRect.top < -tolerance ||
            mainRect.right > innerWidth + tolerance ||
            mainRect.bottom > innerHeight + tolerance,
          asideClipped:
            !asideRect ||
            asideRect.left < -tolerance ||
            asideRect.top < -tolerance ||
            asideRect.right > innerWidth + tolerance ||
            asideRect.bottom > innerHeight + tolerance,
          horizontalOverflows,
          unscrollableVertical,
          hasVisibleHeading: Array.from(document.querySelectorAll("h1, h2"))
            .some((heading) => heading.offsetParent !== null),
        };
      });

      const reasons = [];
      if (runtimeErrors.length) reasons.push(`runtime errors: ${runtimeErrors.join(" | ")}`);
      if (layout.documentOverflowX) reasons.push("document overflows horizontally");
      if (layout.documentOverflowY) reasons.push("document scrolls outside the app shell");
      if (layout.rootClipped) reasons.push("root is clipped by the viewport");
      if (layout.mainClipped) reasons.push("main pane is clipped by the viewport");
      if (layout.asideClipped) reasons.push("sidebar is clipped by the viewport");
      if (layout.horizontalOverflows.length) {
        reasons.push(`internal horizontal overflow: ${JSON.stringify(layout.horizontalOverflows)}`);
      }
      if (layout.unscrollableVertical.length) {
        reasons.push(`cut-off vertical content: ${JSON.stringify(layout.unscrollableVertical)}`);
      }
      if (!layout.hasVisibleHeading) reasons.push("no visible screen heading");

      await page.screenshot({ path: `${outputDir}/${pane}-${viewport.label}.png` });
      if (reasons.length) failures.push(`${pane} (${viewport.label}): ${reasons.join("; ")}`);
      else console.log(`ok ${pane} (${viewport.label})`);
    } catch (error) {
      failures.push(`${pane} (${viewport.label}): ${String(error).split("\n")[0]}`);
    }
  }
  await page.close();
}

await browser.close();
if (failures.length) {
  console.error(failures.join("\n"));
  process.exitCode = 1;
} else {
  console.log(`Layout verification passed for ${panes.length * viewports.length} pane/viewport combinations.`);
}
