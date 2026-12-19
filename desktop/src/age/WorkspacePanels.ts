import { createContext, type ReactNode } from "react";

export const WorkspacePanels = createContext<{
  navigation: ReactNode;
  panel: ReactNode;
  close: () => void;
} | null>(null);
