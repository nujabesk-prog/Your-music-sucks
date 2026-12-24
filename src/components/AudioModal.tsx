import { useEffect, useRef, useState, type ReactNode } from "react";
import { errorText, t, tBackend } from "../lib/i18n";
import {
  apiGetInputLevel,
  apiListAudioDevices,
  apiListInputDevices,
  apiSelectAudioDevice,
  apiStartInputTest,
  apiStopInputTest,
  apiUpdateUserSettings,
} from "../lib/tauri";
import { useLive } from "../lib/useLive";
import { useRoomStore } from "../store/useRoomStore";
import type {
  AudioDeviceInfo,
  InputChannels,
  UserSettings,
} from "../types/room";
import { Switch } from "./Switch";
import { ChevronDown, Mic, Sliders, Speaker, X } from "./icons";

const DEFAULT_DEVICE = "default";
/** Entrée qui capte ce que joue l'ordinateur (`COMPUTER_SOUND` côté Rust). */
const COMPUTER_SOUND = "computer";
/** Un appareil branché ou débranché apparaît dans la liste sans rien faire. */
const REFRESH_INTERVAL_MS = 2000;
const LEVEL_INTERVAL_MS = 100;
/** Sous ce niveau, un live compte comme silencieux (`SILENCE_PEAK` côté Rust). */
const SILENCE_PEAK = 0.003;
const CLIPPING_PEAK = 0.99;
/** Bas de l'échelle du niveau, en décibels. */
const METER_FLOOR_DB = -60;

const CHANNELS = [
  { id: "stereo", label: "Prises 1 et 2" },
  { id: "left", label: "Prise 1" },
  { id: "right", label: "Prise 2" },
] as const satisfies { id: InputChannels; label: string }[];

function DeviceSelect({
  label,
  devices,
  value,
  onChange,
  focused,
}: {
  label: string;
  devices: AudioDeviceInfo[];
  value: string;
  onChange: (id: string) => void;
  focused: boolean;
}) {
  const isKnown = devices.some((device) => device.id === value);
  return (
    <div className="btn relative flex items-center rounded-md border border-white/[0.08] bg-ground text-small">
      <select
        aria-label={label}
        value={value}
        autoFocus={focused}
        onChange={(e) => onChange(e.target.value)}
        className="w-full cursor-pointer appearance-none truncate bg-transparent py-1.5 pl-2.5 pr-8 text-zinc-200"
      >
        {!isKnown && (
          <option value={value} className="bg-panel">
            {value === DEFAULT_DEVICE
              ? t("Par défaut")
              : t("{device} (débranchée)", { device: value })}
          </option>
        )}
        {devices.map((device) => (
          <option key={device.id} value={device.id} className="bg-panel">
            {tBackend(device.name)}
          </option>
        ))}
      </select>
      <ChevronDown className="pointer-events-none absolute right-2.5 h-3.5 w-3.5 text-zinc-400" />
    </div>
  );
}

type LevelState = "silent" | "ok" | "clipping";

/** Niveau de l'entrée, lu dix fois par seconde tant que le composant est affiché. */
function LevelMeter() {
  const fillRef = useRef<HTMLDivElement | null>(null);
  const [state, setState] = useState<LevelState>("silent");

  useEffect(() => {
    let stopped = false;
    let timer = 0;
    const read = async () => {
      const peak = await apiGetInputLevel().catch(() => 0);
      if (stopped) return;
      const db = 20 * Math.log10(Math.max(peak, 1e-6));
      const share = Math.min(1, Math.max(0, 1 - db / METER_FLOOR_DB));
      if (fillRef.current) fillRef.current.style.width = `${share * 100}%`;
      setState(
        peak < SILENCE_PEAK
          ? "silent"
          : peak >= CLIPPING_PEAK
            ? "clipping"
            : "ok",
      );
      timer = window.setTimeout(() => void read(), LEVEL_INTERVAL_MS);
    };
    void read();
    return () => {
      stopped = true;
      window.clearTimeout(timer);
    };
  }, []);

  return (
    <div className="flex min-w-0 flex-1 items-center gap-2">
      <div className="h-2.5 min-w-0 flex-1 border border-white/[0.16] bg-ground">
        <div
          ref={fillRef}
          className={`h-full w-0 ${state === "clipping" ? "bg-rose-400" : "bg-emerald-400"}`}
        />
      </div>
      <span className="w-20 shrink-0 text-small text-zinc-400">
        {state === "silent"
          ? t("Aucun son")
          : state === "clipping"
            ? t("Trop fort")
            : t("Son reçu")}
      </span>
    </div>
  );
}

function Section({
  icon,
  title,
  children,
}: {
  icon: ReactNode;
  title: string;
  children: ReactNode;
}) {
  return (
    <section className="space-y-2.5 rounded-xl border border-white/[0.08] bg-ground p-3.5">
      <h3 className="flex items-center gap-1.5 text-xs font-medium text-white">
        {icon}
        <span>{title}</span>
      </h3>
      {children}
    </section>
  );
}

/** Même liste qu'avant : on garde l'ancienne, pour ne rien redessiner. */
function keepIfSame(known: AudioDeviceInfo[], found: AudioDeviceInfo[]) {
  return JSON.stringify(known) === JSON.stringify(found) ? known : found;
}

function AudioDialog({ focus }: { focus: "input" | "output" }) {
  const setAudioPanel = useRoomStore((s) => s.setAudioPanel);
  const settings = useRoomStore((s) => s.settings);
  const setSettings = useRoomStore((s) => s.setSettings);
  const outputs = useRoomStore((s) => s.devices);
  const setOutputs = useRoomStore((s) => s.setDevices);
  const outputId = useRoomStore((s) => s.selectedDeviceId);
  const setOutputId = useRoomStore((s) => s.setSelectedDeviceId);
  const showToast = useRoomStore((s) => s.showToast);

  const [inputs, setInputs] = useState<AudioDeviceInfo[]>([]);
  const [testing, setTesting] = useState(false);
  const live = useLive();
  const isOnAir = live?.isOwn === true && live.startsIn === 0;

  const inputId = settings.input_device ?? DEFAULT_DEVICE;
  const isComputer = inputId === COMPUTER_SOUND;

  useEffect(() => {
    let stopped = false;
    let timer = 0;
    const refresh = async () => {
      const [foundInputs, foundOutputs] = await Promise.all([
        apiListInputDevices().catch(() => null),
        apiListAudioDevices().catch(() => null),
      ]);
      if (stopped) return;
      if (foundInputs) setInputs((known) => keepIfSame(known, foundInputs));
      if (foundOutputs) {
        setOutputs(keepIfSame(useRoomStore.getState().devices, foundOutputs));
      }
      timer = window.setTimeout(() => void refresh(), REFRESH_INTERVAL_MS);
    };
    void refresh();
    return () => {
      stopped = true;
      window.clearTimeout(timer);
      void apiStopInputTest().catch(() => {});
    };
  }, [setOutputs]);

  // L'appareil testé a changé ou vient d'être rebranché : on l'ouvre de nouveau.
  const inputLabel = inputs.find((device) => device.id === inputId)?.name;
  const isTesting = useRef(false);
  isTesting.current = testing;
  useEffect(() => {
    if (isTesting.current && inputLabel) void apiStartInputTest().catch(() => {});
  }, [inputLabel]);

  // Le live prend l'entrée : le test s'est arrêté de lui-même.
  useEffect(() => {
    if (isOnAir) setTesting(false);
  }, [isOnAir]);

  const save = async (change: Partial<UserSettings>) => {
    const next = { ...useRoomStore.getState().settings, ...change };
    setSettings(await apiUpdateUserSettings(next));
  };

  const startTest = async () => {
    try {
      await apiStartInputTest();
      setTesting(true);
    } catch (err) {
      setTesting(false);
      showToast(errorText(err), "error");
    }
  };

  const toggleTest = () => {
    if (!testing) return void startTest();
    setTesting(false);
    void apiStopInputTest().catch(() => {});
  };

  const changeInput = async (change: Partial<UserSettings>) => {
    try {
      await save(change);
      if (testing) await startTest();
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  const toggleMonitor = async () => {
    const monitor_input = !settings.monitor_input;
    try {
      await save({ monitor_input });
      if (monitor_input && !testing && !isOnAir) await startTest();
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  const changeOutput = async (id: string) => {
    setOutputId(id);
    try {
      await apiSelectAudioDevice(id);
      await save({ output_device: id === DEFAULT_DEVICE ? null : id });
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 px-4">
      <div
        role="dialog"
        aria-modal="true"
        aria-label={t("Entrée et sortie son")}
        onKeyDown={(e) => e.key === "Escape" && setAudioPanel(null)}
        className="dialog max-h-[calc(100vh-2rem)] w-full max-w-md overflow-y-auto rounded-2xl border border-white/[0.1] bg-panel p-5 shadow-2xl"
      >
        <div className="dialog-head mb-4 flex items-center justify-between border-b border-white/[0.08] pb-3">
          <div className="flex items-center gap-2 text-sm font-semibold text-white">
            <Sliders decor className="h-4 w-4 text-indigo-400" />
            <span>{t("Entrée et sortie son")}</span>
          </div>
          <button
            type="button"
            onClick={() => setAudioPanel(null)}
            aria-label={t("Fermer")}
            className="cursor-pointer rounded-md p-1 text-zinc-400 transition hover:bg-white/[0.06] hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="settings-list space-y-4">
          <Section
            icon={<Mic decor className="h-4 w-4 text-indigo-400" />}
            title={t("Entrée, pour vos lives")}
          >
            <DeviceSelect
              label={t("Entrée son")}
              devices={inputs}
              value={inputId}
              focused={focus === "input"}
              onChange={(id) =>
                void changeInput({
                  input_device: id === DEFAULT_DEVICE ? null : id,
                })
              }
            />
            {!isComputer && (
              <div
                role="group"
                aria-label={t("Où est branché l'instrument")}
                className="segmented flex gap-1.5 text-small"
              >
                {CHANNELS.map(({ id, label }) => (
                  <button
                    key={id}
                    type="button"
                    aria-pressed={settings.input_channels === id}
                    onClick={() => void changeInput({ input_channels: id })}
                    className={`flex-1 cursor-pointer rounded-md py-1 transition ${
                      settings.input_channels === id
                        ? "bg-white/[0.1] text-white"
                        : "text-zinc-500 hover:text-zinc-300"
                    }`}
                  >
                    {t(label)}
                  </button>
                ))}
              </div>
            )}
            <p className="text-small leading-relaxed text-zinc-400">
              {isComputer
                ? t(
                    "Tout ce que joue cet ordinateur partira dans le salon : Ableton, mais aussi les notifications.",
                  )
                : t(
                    "Guitare ou micro : choisissez sa prise sur votre carte son, le son sortira des deux côtés. Synthé en stéréo : prises 1 et 2. Ableton : prenez « Son de l'ordinateur » dans la liste.",
                  )}
            </p>
            <div className="flex h-7 items-center gap-3">
              {isOnAir ? (
                <span className="on-air text-small">
                  {t("Vous êtes en direct")}
                </span>
              ) : (
                <button
                  type="button"
                  onClick={toggleTest}
                  className="btn shrink-0 cursor-pointer rounded-md border border-white/[0.08] px-2.5 py-1 text-small text-zinc-200 transition hover:border-white/[0.16]"
                >
                  {testing ? t("Arrêter le test") : t("Tester le niveau")}
                </button>
              )}
              {(isOnAir || testing) && <LevelMeter />}
            </div>
            {isComputer ? (
              <p className="text-small text-zinc-400">
                {t("Vous entendez déjà le son de l'ordinateur.")}
              </p>
            ) : (
              <div className="flex items-start justify-between gap-4">
                <div>
                  <div className="text-small text-zinc-200">
                    {t("M'entendre")}
                  </div>
                  <p className="text-small leading-relaxed text-zinc-400">
                    {t(
                      "Pendant le test et vos lives, sur votre sortie. Avec un micro, mettez un casque pour éviter le sifflement.",
                    )}
                  </p>
                </div>
                <Switch
                  checked={settings.monitor_input}
                  label={t("M'entendre")}
                  onToggle={() => void toggleMonitor()}
                />
              </div>
            )}
            <p className="text-small leading-relaxed text-zinc-400">
              {t(
                "Préparez-vous quand vous voulez : le salon n'entend rien avant votre live.",
              )}
            </p>
          </Section>

          <Section
            icon={<Speaker decor className="h-4 w-4 text-indigo-400" />}
            title={t("Sortie, ce que vous entendez")}
          >
            <DeviceSelect
              label={t("Périphérique de sortie audio")}
              devices={outputs}
              value={outputId}
              focused={focus === "output"}
              onChange={(id) => void changeOutput(id)}
            />
          </Section>
        </div>
      </div>
    </div>
  );
}

/** Réglages de l'entrée et de la sortie son, ouverts depuis la barre du haut. */
export function AudioModal() {
  const audioPanel = useRoomStore((s) => s.audioPanel);
  return audioPanel && <AudioDialog focus={audioPanel} />;
}
