import {
  Fragment,
  useCallback,
  useEffect,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { CadApp } from "../app/cad-app";
import { CadEngine, KeyAction, coreVersion, loadEngine } from "../cad/engine";
import { CanvasView } from "./CanvasView";
import { CommandLine } from "./CommandLine";
import { ExportWarning } from "./ExportWarning";
import { PdfPageDialog } from "./PdfPageDialog";
import { Failure } from "./Failure";
import { Header } from "./Header";
import { ImportReport } from "./ImportReport";
import { Recovery } from "./Recovery";
import { SaveAgain } from "./SaveAgain";
import { LayersPanel } from "./LayersPanel";
import { About } from "./About";
import { HatchDialog } from "./HatchDialog";
import { AccountButton, AccountDialog } from "./AccountDialog";
import { MenuBar } from "./MenuBar";
import type { MenuAction, Panel } from "./menu-model";
import { MENUS } from "./menus";
import { PropertiesPanel } from "./PropertiesPanel";
import { ShortcutMenu } from "./ShortcutMenu";
import { AiPanel } from "./AiPanel";
import { Divider, sizeStyle, usePanelSizes, WidthHandle, type DockedPanel } from "./PanelSizes";
import { keptByBrowser } from "../app/browser-storage";
import { AiAssistant, browserSessionStore } from "../app/ai-assistant";
import { httpAiClient, REQUEST_IMAGE_SIDE } from "../app/ai-client";
import { AI_SERVICE_URL } from "../app/ai-service";
import { countEvent } from "../app/counts";
import { commands, flangeIn } from "../flange/flange";
import { askedIn } from "../app/ask-link";
import { StatusBar } from "./StatusBar";
import { TextEditor } from "./TextEditor";
import { SettingsPanel } from "./SettingsPanel";
import { Toolbar } from "./Toolbar";

type CoreState =
  | { status: "loading" }
  | { status: "ready"; app: CadApp; assistant: AiAssistant; version: string }
  | { status: "failed"; reason: string };

/** A sign-in link opens the app with its token in the fragment. */
const SIGNING_IN = typeof window !== "undefined" && window.location.hash.includes("ai-sign-in=");

/** The assistant over the app, talking to this build's service, if it has one (ADR-0037). */
function assistantFor(app: CadApp): AiAssistant {
  return new AiAssistant(
    {
      aiContext: () => app.engine.aiContext(),
      unit: () => app.engine.uiState().unit,
      propose: (intent, picture) => app.propose(intent, picture),
      pickPicture: () => app.pickPicture(REQUEST_IMAGE_SIDE),
      acceptProposal: () => app.acceptProposal(),
      rejectProposal: () => app.rejectProposal(),
      proposalSummary: () => app.engine.proposalSummary(),
      // Beside the app, so the drawing in this tab is not left (ADR-0002).
      openPage: (url) => void window.open(url, "_blank", "noopener"),
      copyText: (text) => navigator.clipboard.writeText(text),
      count: countEvent,
    },
    AI_SERVICE_URL ? httpAiClient(AI_SERVICE_URL) : undefined,
    browserSessionStore,
  );
}

/** Whether a part of the shell is shown, and how to flip it. */
export interface Visibility {
  visible: boolean;
  toggle: () => void;
  /** Shown, whatever it was; the same function throughout. */
  show: () => void;
}

/** Whether the toolbar or a panel is shown is a UI preference: it lives in the browser, not in the drawing. */
function useVisibilityPreference(key: string, shownAtFirst = true): Visibility {
  const [visible, setVisible] = useState(() => {
    const kept = keptByBrowser.read(key);
    return kept === null ? shownAtFirst : kept !== "hidden";
  });
  const toggle = () =>
    setVisible((current) => {
      keptByBrowser.write(key, current ? "hidden" : "shown");
      return !current;
    });
  const show = useCallback(() => {
    keptByBrowser.write(key, "shown");
    setVisible(true);
  }, [key]);
  return { visible, toggle, show };
}

export function App() {
  const [core, setCore] = useState<CoreState>({ status: "loading" });
  const [about, setAbout] = useState(false);
  const [hatch, setHatch] = useState(false);
  const closeHatch = useCallback(() => setHatch(false), []);
  const [account, setAccount] = useState(false);
  const closeAccount = useCallback(() => setAccount(false), []);
  const toolbar = useVisibilityPreference("cadslate2d.toolbar");
  const layers = useVisibilityPreference("cadslate2d.layers");
  const properties = useVisibilityPreference("cadslate2d.properties");
  // Off until the user opens it (ADR-0037), or comes back from a sign-in link.
  // The AI panel is open from the start in a build that has the service.
  const ai = useVisibilityPreference("cadslate2d.ai", SIGNING_IN || AI_SERVICE_URL !== undefined);
  const { show: showAi } = ai;
  const { sizes, update: resize } = usePanelSizes();

  useEffect(() => {
    let cancelled = false;
    let app: CadApp | undefined;
    // Back from Checkout or the billing portal, the plan may have changed.
    let comeBack: (() => void) | undefined;
    loadEngine().then(
      () => {
        if (cancelled) return;
        const cad = new CadApp(new CadEngine());
        app = cad;
        countEvent("app-visit");
        const assistant = assistantFor(app);
        // A proposal the drawing has moved on from leaves the panel (#589).
        // An engine that has stopped answers nothing more.
        cad.ui.subscribe(() => {
          if (!cad.ui.getSnapshot().failure) assistant.follow();
        });
        setCore({ status: "ready", app, assistant, version: coreVersion() });
        // A drawing kept by a tab that closed before exporting is offered back.
        // Then the part a page's link asked for, which leaves the address
        // bar, so that a reload does not draw it again.
        const flange = flangeIn(window.location.hash);
        // Or the request a page of the tutorial gives to try, taken off likewise.
        const request = askedIn(window.location.hash);
        if (flange || request)
          history.replaceState(null, "", window.location.pathname + window.location.search);
        void cad.start().then(() => {
          if (flange && !cancelled) cad.openPart(commands(flange));
        });
        if (request && AI_SERVICE_URL) {
          showAi();
          assistant.suggest(request);
        }
        comeBack = () => void assistant.refresh();
        window.addEventListener("focus", comeBack);
        // A sign-in link's token is spent, and taken off the address bar.
        void assistant.start(window.location.hash).then((rest) => {
          if (rest !== window.location.hash) {
            history.replaceState(
              null,
              "",
              `${window.location.pathname}${window.location.search}${rest}`,
            );
          }
        });
      },
      (cause: unknown) => !cancelled && setCore({ status: "failed", reason: String(cause) }),
    );
    return () => {
      cancelled = true;
      if (comeBack) window.removeEventListener("focus", comeBack);
      app?.dispose();
    };
  }, [showAi]);

  // Local-first means the only copy of unexported work is in this tab.
  const app = core.status === "ready" ? core.app : undefined;
  const ui = useSyncExternalStore(
    app?.ui.subscribe ?? (() => () => {}),
    app?.ui.getSnapshot ?? (() => undefined),
  );
  // With nothing drawn or opened, the title stays index.html's, which says
  // what the program is: it is the one a search engine shows.
  const [pageTitle] = useState(() => document.title);
  useEffect(() => {
    const name = ui?.documentName;
    const marker = ui?.unsavedChanges ? "• " : "";
    if (name) document.title = `${marker}${name} — CadSlate2D`;
    else document.title = marker ? `${marker}CadSlate2D` : pageTitle;
  }, [ui?.documentName, ui?.unsavedChanges, pageTitle]);
  useEffect(() => {
    if (!app) return;
    const guard = (event: BeforeUnloadEvent) => {
      // After the engine has stopped, leaving loses nothing more: the
      // reload is the way back.
      const { unsavedChanges, failure } = app.ui.getSnapshot();
      if (unsavedChanges && !failure) event.preventDefault();
    };
    window.addEventListener("beforeunload", guard);
    return () => window.removeEventListener("beforeunload", guard);
  }, [app]);

  if (core.status !== "ready") {
    const failed = core.status === "failed";
    return (
      <div className="shell">
        <Header coreVersion="" />
        <section className="canvas-region" aria-label="Model space">
          <p
            className={`canvas-region__message${failed ? " canvas-region__message--error" : ""}`}
            role={failed ? "alert" : "status"}
          >
            {failed ? `The CAD core failed to load: ${core.reason}` : "Loading…"}
          </p>
        </section>
      </div>
    );
  }

  const visibility: Record<Panel, Visibility> = { toolbar, layers, properties, ai };
  // What a menu item names, carried out (ADR-0034): a macro typed into the
  // command line, or a part of the shell shown or hidden.
  const act = (action: MenuAction) => {
    if ("macro" in action) core.app.runMacro(action.macro);
    else if ("panel" in action) visibility[action.panel].toggle();
    else if ("input" in action) core.app.submitText(action.input);
    else if ("cancel" in action) core.app.key(KeyAction.Escape);
    else if ("show" in action) {
      visibility[action.show].show();
      requestAnimationFrame(() =>
        document
          .querySelector(`[data-panel="${action.show}"]`)
          ?.scrollIntoView({ block: "nearest" }),
      );
    } else if ("page" in action) window.open(action.page, "_blank", "noopener");
    else if (action.dialog === "about") setAbout(true);
    else if (action.dialog === "hatch") setHatch(true);
  };
  const panels = layers.visible || properties.visible || ai.visible;
  const shell = ["shell", toolbar.visible && "shell--with-toolbar", panels && "shell--with-panels"]
    .filter(Boolean)
    .join(" ");
  // The docked panels shown, top to bottom, with a divider between each two.
  const docked: [DockedPanel, ReactNode][] = [];
  if (layers.visible) docked.push(["layers", <LayersPanel app={core.app} />]);
  if (properties.visible) docked.push(["properties", <PropertiesPanel app={core.app} />]);
  if (ai.visible)
    docked.push([
      "ai",
      <AiPanel
        assistant={core.assistant}
        privacyUrl={AI_SERVICE_URL ? new URL("privacy", AI_SERVICE_URL).href : undefined}
        pricingUrl={AI_SERVICE_URL ? new URL("pricing", AI_SERVICE_URL).href : undefined}
      />,
    ]);
  return (
    <div className={shell} style={sizeStyle(sizes)}>
      <Header
        coreVersion={core.version}
        account={<AccountButton assistant={core.assistant} onOpen={() => setAccount(true)} />}
      />
      <MenuBar
        app={core.app}
        menus={MENUS}
        panels={{
          toolbar: toolbar.visible,
          layers: layers.visible,
          properties: properties.visible,
          ai: ai.visible,
        }}
        onAction={act}
      />
      {toolbar.visible && <Toolbar app={core.app} />}
      <CanvasView app={core.app} />
      <ShortcutMenu app={core.app} onAction={act} />
      <ImportReport app={core.app} />
      <ExportWarning app={core.app} />
      <SaveAgain app={core.app} />
      <PdfPageDialog app={core.app} />
      <Recovery app={core.app} />
      <Failure app={core.app} />
      {about && <About version={core.version} onClose={() => setAbout(false)} />}
      {hatch && <HatchDialog app={core.app} onClose={closeHatch} />}
      {account && (
        <AccountDialog
          assistant={core.assistant}
          privacyUrl={AI_SERVICE_URL ? new URL("privacy", AI_SERVICE_URL).href : undefined}
          pricingUrl={AI_SERVICE_URL ? new URL("pricing", AI_SERVICE_URL).href : undefined}
          onClose={closeAccount}
        />
      )}
      <TextEditor app={core.app} />
      <SettingsPanel app={core.app} />
      <CommandLine app={core.app} />
      {panels && (
        <div className="panels">
          <WidthHandle sizes={sizes} update={resize} />
          {docked.map(([panel, element], index) => {
            const above = docked[index - 1]?.[0];
            return (
              <Fragment key={panel}>
                {above && <Divider above={above} below={panel} sizes={sizes} update={resize} />}
                {element}
              </Fragment>
            );
          })}
        </div>
      )}
      <StatusBar app={core.app} />
    </div>
  );
}
