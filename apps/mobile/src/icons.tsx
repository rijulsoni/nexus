import Svg, { Path } from "react-native-svg";
import { color } from "./theme";

const PATHS = {
  keyboard: "M3 6.5h18v11H3zM6.5 10h.01M10 10h.01M14 10h.01M17.5 10h.01M8 14h8",
  share: "M12 15V4M8 7.5 12 3.5l4 4M5 13v6.5h14V13",
  close: "M6.5 6.5l11 11M17.5 6.5l-11 11",
  windows: "M4 5h7v6H4zM13.5 5H20v9h-6.5zM4 13.5h7V19H4zM13.5 16.5H20V19h-6.5z",
  left: "M14.5 6l-6 6 6 6",
  right: "M9.5 6l6 6-6 6",
  photo: "M4 5h16v14H4zM4 16l4.5-4.5 4 4 3-3L20 17M15.5 9h.01",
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
