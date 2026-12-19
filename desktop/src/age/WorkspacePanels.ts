import { createContext, type ReactNode } from "react";

export const WorkspacePanels = createContext<{
  navigation: ReactNode;
  panel: ReactNode;
  revision?: number;
  close: () => void;
} | null>(null);
