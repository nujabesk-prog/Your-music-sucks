import { useEffect, useRef } from "react";

const COLS = 49;
const ROWS = 27;
/** Largeur d'un caractère de Hack rapportée à la hauteur de ligne du dessin. */
const CELL_RATIO = 0.602;
const FRAME_COUNT = 12;
const FRAME_MS = 500;
/** Du sillon le plus sombre au plus éclairé. */
const SHADES = " .:-=+";
const LABEL: Record<number, string> = {
  [-2]: "YOUR MUSIC",
  0: "( )",
  2: "SUCKS",
};

/** Bras de lecture, dessiné par-dessus le disque : [ligne, colonne, texte]. */
type Stroke = [row: number, col: number, text: string];
const ARM_BASE: Stroke[] = [
  [0, 50, ".---."],
  [1, 50, "| o |"],
  [2, 50, "'-+-'"],
];
const ARM_PLAYING: Stroke[] = [
  ...ARM_BASE,
  ...Array.from({ length: 5 }, (_, i): Stroke => [3 + i, 52, "|"]),
  ...Array.from({ length: 11 }, (_, i): Stroke => [8 + i, 51 - i, "/"]),
  [19, 38, "[#]"],
];
const ARM_RESTING: Stroke[] = [
  ...ARM_BASE,
  ...Array.from({ length: 16 }, (_, i): Stroke => [3 + i, 52, "|"]),
  [19, 51, "[#]"],
];

function drawFrame(step: number, arm: Stroke[]): string {
  // Deux reflets opposés : un demi-tour suffit à boucler.
  const light = (step / FRAME_COUNT) * Math.PI;
  const midRow = (ROWS - 1) / 2;
  const midCol = (COLS - 1) / 2;
  const grid = Array.from({ length: ROWS }, (_, row) =>
    Array.from({ length: COLS + 7 }, (_, col) => {
      const y = (row - midRow) / midRow;
      const x = ((col - midCol) * CELL_RATIO) / midRow;
      const radius = Math.hypot(x, y);
      if (radius > 1.02) return " ";
      if (radius > 0.94) return "#";
      if (radius < 0.4) return " ";
      if (radius < 0.47) return "o";
      const glow = Math.cos(Math.atan2(y, x) - light) ** 6;
      const groove = Math.round(radius * midRow) % 2;
      return SHADES[Math.round(1 + groove + glow * 3)];
    }),
  );
  const write = (row: number, col: number, text: string) => {
    [...text].forEach((char, i) => {
      grid[row][col + i] = char;
    });
  };
  for (const [offset, text] of Object.entries(LABEL)) {
    const col = Math.round(midCol - (text.length - 1) / 2);
    write(midRow + Number(offset), col, text);
  }
  for (const stroke of arm) write(...stroke);
  return grid.map((line) => line.join("").trimEnd()).join("\n");
}

/**
 * Vinyle du thème rétro : du texte, redessiné deux fois par seconde. La pochette
 * est une image fixe posée sur l'étiquette, qui reste visible en son absence.
 */
export function AsciiVinyl({
  playing,
  still,
  coverUrl,
}: {
  playing: boolean;
  still: boolean;
  coverUrl: string | null;
}) {
  const ref = useRef<HTMLPreElement | null>(null);

  useEffect(() => {
    const pre = ref.current;
    if (!pre) return;
    const arm = playing ? ARM_PLAYING : ARM_RESTING;
    pre.textContent = drawFrame(0, arm);
    if (!playing || still) return;

    let step = 0;
    const frames = Array.from({ length: FRAME_COUNT }, (_, i) =>
      drawFrame(i, arm),
    );
    const timer = window.setInterval(() => {
      step = (step + 1) % FRAME_COUNT;
      pre.textContent = frames[step];
    }, FRAME_MS);
    return () => window.clearInterval(timer);
  }, [playing, still]);

  return (
    <div aria-hidden="true" className="ascii-vinyl">
      <pre ref={ref} />
      {coverUrl && (
        <img
          key={coverUrl}
          src={coverUrl}
          alt=""
          referrerPolicy="no-referrer"
          className="retro-cover ascii-vinyl-cover"
        />
      )}
    </div>
  );
}
