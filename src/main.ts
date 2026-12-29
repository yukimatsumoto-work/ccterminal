import "./styles.css";
import { createFrame } from "./frame";
import * as ipc from "./ipc";

const frame = createFrame(document.querySelector<HTMLElement>("#app")!, {
  exit: () => void ipc.exitApp(),
  add: () => {},
  split: () => {},
  toggleFolder: () => {},
});
frame.show("main");
frame.setEmpty(true);
