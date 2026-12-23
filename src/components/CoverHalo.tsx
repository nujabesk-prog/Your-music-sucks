import { useEffect, useRef } from "react";

/** Un pixel du dessin couvre 20 px à l'écran : 1240 px affichés pour 62 calculés. */
const SIZE = 62;
const COVER_SIZE = 30;
const SIGMA = 5.4;
const REACH = 16;

const WEIGHTS = Array.from({ length: 2 * REACH + 1 }, (_, i) =>
  Math.exp(-((i - REACH) ** 2) / (2 * SIGMA ** 2)),
);
const WEIGHT_SUM = WEIGHTS.reduce((sum, weight) => sum + weight, 0);

function createLayer(): CanvasRenderingContext2D | null {
  const canvas = document.createElement("canvas");
  canvas.width = SIZE;
  canvas.height = SIZE;
  return canvas.getContext("2d");
}

/** Flou gaussien dans une direction : somme de copies décalées et pondérées. */
function blurInto(
  target: CanvasRenderingContext2D,
  source: HTMLCanvasElement,
  dx: number,
  dy: number,
) {
  target.globalCompositeOperation = "lighter";
  WEIGHTS.forEach((weight, i) => {
    target.globalAlpha = weight / WEIGHT_SUM;
    target.drawImage(source, (i - REACH) * dx, (i - REACH) * dy);
  });
}

/**
 * Halo flou aux couleurs de la pochette, calculé une seule fois par morceau.
 * Un `filter: blur()` serait recalculé à chaque image tant que le vinyle tourne.
 */
export function CoverHalo({ coverUrl }: { coverUrl: string }) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    const target = canvasRef.current?.getContext("2d");
    const disc = createLayer();
    const row = createLayer();
    if (!target || !disc || !row) return;

    const image = new Image();
    image.referrerPolicy = "no-referrer";
    image.onload = () => {
      const side = Math.min(image.naturalWidth, image.naturalHeight);
      disc.arc(SIZE / 2, SIZE / 2, COVER_SIZE / 2, 0, 2 * Math.PI);
      disc.clip();
      disc.imageSmoothingQuality = "high";
      disc.drawImage(
        image,
        (image.naturalWidth - side) / 2,
        (image.naturalHeight - side) / 2,
        side,
        side,
        (SIZE - COVER_SIZE) / 2,
        (SIZE - COVER_SIZE) / 2,
        COVER_SIZE,
        COVER_SIZE,
      );
      blurInto(row, disc.canvas, 1, 0);
      target.clearRect(0, 0, SIZE, SIZE);
      blurInto(target, row.canvas, 0, 1);
    };
    image.src = coverUrl;
    return () => {
      image.onload = null;
    };
  }, [coverUrl]);

  return (
    <canvas
      ref={canvasRef}
      width={SIZE}
      height={SIZE}
      aria-hidden="true"
      className="absolute left-1/2 top-1/2 h-[1240px] w-[1240px] max-w-none -translate-x-1/2 -translate-y-1/2 opacity-20"
    />
  );
}
