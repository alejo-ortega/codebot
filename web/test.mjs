import { chromium } from "playwright";
import assert from "node:assert/strict";
import { tmpdir } from "node:os";
const url = process.env.CODEBOT_URL || "http://127.0.0.1:4401";
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM_PATH,
  args: ["--enable-unsafe-swiftshader"],
});
try {
  console.log("Chromium", browser.version());
  const errors = [];
  async function run(width, height, stress = false) {
    const page = await browser.newPage({
      viewport: { width, height },
      deviceScaleFactor: width === 390 ? 2 : 1,
    });
    page.on("pageerror", (err) => {
      errors.push(err);
      console.error(err);
    });
    if (stress) {
      const files = Array.from({ length: 50000 }, (_, i) => ({
        path: "packages/p" + (i % 50) + "/f" + i + ".ts",
        lang: "typescript",
        symbols: [],
      }));
      const edges = files.flatMap((_, i) =>
        [1, 50, 101].map((offset) => [i, (i + offset) % files.length]),
      );
      await page.route("**/graph.json", (r) =>
        r.fulfill({ json: { files, edges, indexed: 0, repo: "stress" } }),
      );
    }
    await page.goto(url);
    await page.waitForSelector("#loading[hidden]", {
      state: "attached",
      timeout: 30000,
    });
    const first = await page.evaluate(async () => {
      await new Promise((r) =>
        requestAnimationFrame(() => requestAnimationFrame(r)),
      );
      return Math.round(performance.now());
    });
    const name = stress ? "stress" : String(width);
    console.log(name, "load incl navigation (ms)", first);
    await page.screenshot({ path: tmpdir() + "/codebot-" + name + ".png" });
    if (width === 1440) {
      const fps = await page.evaluate(async () => {
        const target = document.querySelector(".sigma-mouse");
        const fire = (type, x) =>
          target.dispatchEvent(
            new MouseEvent(type, {
              clientX: x,
              clientY: 220,
              bubbles: true,
              button: 0,
              buttons: 1,
            }),
          );
        fire("mousedown", 450);
        const start = performance.now();
        let n = 0;
        while (performance.now() - start < 2000) {
          await new Promise(requestAnimationFrame);
          fire("mousemove", 450 + Math.sin(n++ / 10) * 100);
        }
        if (!document.querySelector("#surface").style.transform)
          throw Error("Pan did not move");
        fire("mouseup", 500);
        return Math.round((n * 1000) / (performance.now() - start));
      });
      console.log(name, "pan fps", fps);
      const zoom = await page.evaluate(async () => {
        const target = document.querySelector(".sigma-mouse");
        const start = performance.now();
        let n = 0;
        while (performance.now() - start < 2000) {
          await new Promise(requestAnimationFrame);
          target.dispatchEvent(
            new WheelEvent("wheel", {
              bubbles: true,
              cancelable: true,
              clientX: 700,
              clientY: 400,
              deltaY: n++ % 40 < 20 ? -10 : 8,
            }),
          );
        }
        return Math.round((n * 1000) / (performance.now() - start));
      });
      console.log(name, "zoom fps", zoom);
      await page.waitForTimeout(300);
      assert.equal(
        await page.locator("#surface").evaluate((el) => el.style.transform),
        "",
      );
      if (stress) {
        await page.click('#packages button[title="p0"]');
        await page.waitForSelector("#crumb");
        assert.equal(await page.locator(".tree button").count(), 1000);
      }
    }
    if (!stress) {
      await page.click("#repo");
      await page.waitForSelector("#repositories a[aria-current]");
      await page.keyboard.press("Escape");
      await page.click("#ask");
      await page.fill("#query input", "createRenderer");
      await page.keyboard.press("Enter");
      await page.waitForSelector("#results button.active");
      await page.keyboard.press("Enter");
      await page.waitForSelector("#details button.active");
      await page.click("#close");
      await page.keyboard.press("Escape");
      await page.keyboard.press("Control+k");
      const ms = await page.evaluate(() => {
        const input = document.querySelector("input");
        input.value = "renderer.ts";
        const t = performance.now();
        input.dispatchEvent(new Event("input"));
        return performance.now() - t;
      });
      console.log("search ms", ms);
      await page.keyboard.press("Enter");
      await page.waitForSelector("#details h2");
      assert.equal(await page.textContent("#details h2"), "renderer.ts");
      await page.click("#details .focus");
      await page.waitForSelector("#crumb");
      await page.click("#close");
      await page.keyboard.press("Escape");
      await page.click("nav button:nth-child(3)");
      if (width <= 800) await page.click("#expand");
      await page.click('#packages button[title="reactivity"]');
      await page.waitForSelector("#crumb");
      await page.click("#plus");
      await page.waitForTimeout(350);
      assert.notEqual(await page.textContent("#zoom"), "100%");
      await page.keyboard.press("f");
      if (width > 800) {
        await page.click("#all");
        await page.click("#langs button:first-child");
        await page.waitForSelector("#langs .off");
        await page.click("#all");
        await page.click("nav button:nth-child(2)");
      }
    }
    await page.close();
  }
  await run(1440, 900);
  await run(1280, 720);
  await run(390, 844);
  await run(1440, 900, true);
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
}
