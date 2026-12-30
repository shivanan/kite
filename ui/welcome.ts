import { invoke } from "@tauri-apps/api/core";
import { say } from "./toast";

type Step = "start" | "file" | "browser";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

/** Fills the window until there is an account: the way in on a new Mac. */
export class Welcome {
  private step: Step = "start";
  /** Goes up with each sign-in, so that one you cancelled can't change the screen later. */
  private attempt = 0;
  private hasApp = false;

  /** `signedIn` runs once there is an account. */
  constructor(private signedIn: () => Promise<unknown>) {
    $("welcome-sign-in").onclick = () => (this.hasApp ? void this.signIn() : this.show("file"));
    $("welcome-help").onclick = () => {
      if (this.step !== "start") $(this.step === "file" ? "welcome-back" : "welcome-cancel").click();
      this.show("file");
      document.querySelector<HTMLDetailsElement>("#welcome details")!.open = true;
    };
    $("welcome-again").onclick = () => void invoke("open_sign_in_again");
    $("welcome-choose").onclick = $("welcome-other").onclick = () => $("welcome-file").click();
    $("welcome-back").onclick = () => this.show("start");
    $("welcome-cancel").onclick = () => {
      this.attempt++;
      void invoke("cancel_sign_in");
      this.show("start");
    };
    $("welcome-console").onclick = () => void invoke("open_url", { url: "https://console.cloud.google.com/auth/clients" });
    const input = $<HTMLInputElement>("welcome-file");
    input.onchange = () => {
      const file = input.files?.[0];
      input.value = "";
      if (file) void this.useFile(file);
    };
    $("welcome").addEventListener("keydown", (e) => {
      if (e.key === "Escape" && this.step !== "start") $(this.step === "file" ? "welcome-back" : "welcome-cancel").click();
    });
  }

  get isOpen() {
    return !$("welcome").hidden;
  }

  /** Shows or leaves the screen. `available` are accounts that signed in before but aren't in Kite. */
  async update(accounts: number, available: string[]) {
    const open = !accounts;
    if (open) {
      const again = $("welcome-available");
      if (again.dataset.key !== available.join()) {
        again.dataset.key = available.join();
        again.replaceChildren(...available.map((email) => {
          const button = document.createElement("button");
          button.type = "button";
          button.textContent = `Continue as ${email}`;
          button.onclick = () => void this.run(() => invoke("connect", { email }));
          return button;
        }));
      }
    }
    if (open === this.isOpen) return;
    $("welcome").hidden = !open;
    // What is behind it can't be reached with Tab either.
    for (const id of ["inbox", "calendar", "conversation"]) $(id).inert = open;
    if (!open) return $("list").focus();
    this.show("start");
    try {
      this.hasApp = (await invoke<boolean>("google_app")) === true;
    } catch (e) {
      this.complain(e);
    }
    this.show(this.step, true);
  }

  private show(step: Step, keep = false) {
    this.step = step;
    if (!keep) $("welcome-problem").textContent = "";
    for (const part of document.querySelectorAll<HTMLElement>("#welcome [data-step]")) part.hidden = part.dataset.step !== step;
    $("welcome-other").hidden = !this.hasApp;
    document.querySelector<HTMLDetailsElement>("#welcome details")!.open = false;
    // Ready for Enter, but only marked once you use the keys.
    const quiet: FocusOptions & { focusVisible?: boolean } = { focusVisible: false };
    document.querySelector<HTMLElement>(`#welcome [data-step="${step}"] button`)?.focus(quiet);
  }

  private complain(problem: unknown) {
    $("welcome-problem").textContent = String(problem);
  }

  private async useFile(file: File) {
    try {
      await invoke("use_google_app", { file: await file.text() });
    } catch (e) {
      return this.complain(e);
    }
    this.hasApp = true;
    await this.signIn();
  }

  private signIn() {
    this.show("browser");
    return this.run(() => invoke("sign_in", { calendar: true }));
  }

  private async run(action: () => Promise<unknown>) {
    const attempt = ++this.attempt;
    try {
      await action();
      await this.signedIn();
      if (!this.isOpen) say("You're signed in. Your newest emails arrive first.", { time: 10_000 });
    } catch (e) {
      if (attempt !== this.attempt) return;
      this.show("start");
      this.complain(e);
    }
  }
}
