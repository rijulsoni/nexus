import Svg, { Path } from "react-native-svg";
import { color } from "./theme";

const PATHS = {
  keyboard: "M3 6.5h18v11H3zM6.5 10h.01M10 10h.01M14 10h.01M17.5 10h.01M8 14h8",
  more: "M5 5h5v5H5zM14 5h5v5h-5zM5 14h5v5H5zM16.5 14v5M14 16.5h5",
  apps4: "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z",
  play: "M5 6.500v11l7.500-5.500zM15.500 7v10M19 7v10",
  previous: "M18 6.500v11L9 12zM6 6.500v11",
  next: "M6 6.500v11l9-5.500zM18 6.500v11",
  back: "M11.500 7l-5 5 5 5M17.500 7l-5 5 5 5",
  forward: "M6.500 7l5 5-5 5M12.500 7l5 5-5 5",
  mute: "M4 9.500h3.500L12 6v12l-4.500-3.500H4zM15.500 10l4 4M19.500 10l-4 4",
  sound: "M4 9.500h3.500L12 6v12l-4.500-3.500H4zM15.500 9a4.200 4.200 0 0 1 0 6M18 6.500a7.800 7.800 0 0 1 0 11",
  displays: "M8 4h13v9H8zM3 9.500h2.500M3 9.500V18h12.500v-2.500M7 21h5",
  media: "M4 5h16v14H4zM10 9v6l5-3z",
  slides: "M3.500 5h17M5 5v10.500h14V5M12 15.500V19M8.500 20.500 12 19l3.500 1.500M10.500 8v4.500l3.500-2.250z",
  restart: "M19 12a7 7 0 1 1-2.200-5.100M19 4.500V8h-3.500",
  apps: "M4 5h16v14H4zM4 9h16M6.500 7h.01M9 7h.01",
  air: "M9 9.500h6v11H9zM12 13h.01M8.500 6.500a5 5 0 0 1 7 0M6 4a8.500 8.500 0 0 1 12 0",
  lock: "M6 11h12v9H6zM8.500 11V8a3.500 3.500 0 0 1 7 0v3M12 14.500v2",
  check: "M6 12.500l4 4 8-9",
  close: "M6.5 6.5l11 11M17.5 6.5l-11 11",
  windows: "M4 5h7v6H4zM13.5 5H20v9h-6.5zM4 13.5h7V19H4zM13.5 16.5H20V19h-6.5z",
  left: "M14.5 6l-6 6 6 6",
  right: "M9.5 6l6 6-6 6",
  power: "M12 4v8M7.500 7a7 7 0 1 0 9 0",
  screen: "M3 5h18v11.500H3zM9 20h6M12 16.500V20",
  larger: "M14.500 4H20v5.500M9.500 20H4v-5.500M20 4l-6.500 6.500M4 20l6.500-6.500",
  smaller: "M19 10h-5.500V4.500M5 14h5.500v5.500M13.500 10 20 3.500M10.500 14 4 20.500",
  fill: "M3 5h18v14H3zM10 9l-3 3 3 3M14 9l3 3-3 3M7 12h10",
  fit: "M3 5h18v14H3zM8 5v14M16 5v14",
  photo: "M4 5h16v14H4zM4 16l4.5-4.5 4 4 3-3L20 17M15.5 9h.01",
  files: "M3 6h6l2 2.500h10V19H3z",
  file: "M7 3.5h7L18.5 8v12.5H7zM14 3.5V8h4.5",
  toComputer: "M4 5h16v10H4zM9 19.5h6M12 12.500V7.500M9.800 9.700 12 7.500l2.200 2.200",
  toPhone: "M7.500 3.500h9v17h-9zM12 8v6M9.800 11.800 12 14l2.200-2.200",
};
export type IconName = keyof typeof PATHS;

export function Icon(props: { name: IconName; size?: number; tint?: string }) {
  const size = props.size ?? 24;
  return (
    <Svg width={size} height={size} viewBox="0 0 24 24" fill="none">
      <Path
        d={PATHS[props.name]}
        stroke={props.tint ?? color.text}
        strokeWidth={1.8}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </Svg>
  );
}
