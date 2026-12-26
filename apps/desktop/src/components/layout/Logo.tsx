import logo from "../../../src-tauri/icons/128x128.png";

export function Logo({ size = 34, className }: { size?: number; className?: string }) {
  return <img src={logo} width={size} height={size} alt="LabVPN" draggable={false} className={className} />;
}
