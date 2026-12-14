import { useState } from "react";
import { ExternalLink, MonitorCog } from "lucide-react";
import { openUrl, type GpuInfo } from "./api";

const DOWNLOAD: Record<GpuInfo["vendor"], string | null> = {
  nvidia: "https://www.nvidia.com/drivers/",
  amd: "https://www.amd.com/en/support/download/drivers.html",
  intel: "https://www.intel.com/content/www/us/en/support/detect.html",
  other: null,
};
const VENDOR: Record<GpuInfo["vendor"], string> = { nvidia: "NVIDIA", amd: "AMD", intel: "Intel", other: "" };

/** Days since a YYYY-MM-DD date, or null. */
function driverAgeDays(date: string | null, now: number): number | null {
  if (!date) return null;
  const t = Date.parse(`${date}T00:00:00Z`);
  return Number.isFinite(t) ? Math.max(0, Math.floor((now - t) / 86_400_000)) : null;
}

/**
 * Warns when the GPU driver is old. Only the driver's own date is used (no
 * vendor lookup): NVIDIA and AMD ship several drivers a year, so one older
 * than ~3 months is almost certainly not the latest.
 */
export default function DriverCheck({ gpus }: { gpus: GpuInfo[] }) {
  const [now] = useState(() => Date.now());
  const gpu = gpus.find((g) => g.vendor === "nvidia" || g.vendor === "amd") ?? gpus.find((g) => g.vendor === "intel");
  if (!gpu) return null;
  const age = driverAgeDays(gpu.driverDate, now);
  if (age === null || age < 90) return null;
  const url = DOWNLOAD[gpu.vendor];
  const months = Math.floor(age / 30);
  return (
    <div className={`callout ${age >= 180 ? "" : "info"}`} style={{ marginTop: 16, alignItems: "center" }}>
      <MonitorCog size={18} />
      <span style={{ flex: 1 }}>
        O driver da gráfica ({gpu.driverLabel ?? gpu.driverVersion ?? "?"}, de {gpu.driverDate}) tem {months} meses.
        {age >= 180 ? " Está desatualizado: " : " Provavelmente há um mais recente: "}
        drivers novos costumam trazer correções e mais FPS em jogos como o CS2.
      </span>
      {url && <button className="btn" onClick={() => void openUrl(url)}>Drivers {VENDOR[gpu.vendor]} <ExternalLink size={14} /></button>}
    </div>
  );
}
