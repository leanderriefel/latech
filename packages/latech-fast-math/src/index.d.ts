export type TrustContext = {
  command: "\\href" | "\\url" | "\\includegraphics" | "\\htmlClass" | "\\htmlId" |
    "\\htmlStyle" | "\\htmlData";
  url?: string;
  protocol?: string;
  class?: string;
  id?: string;
  style?: string;
  attributes?: Record<string, string>;
};

export type TrustFunction = (context: TrustContext) => boolean;

export interface RenderOptions {
  displayMode?: boolean;
  trust?: boolean | TrustFunction;
}

export declare class ParseError extends Error {
  /** Zero-based UTF-16 offset in the original expression. */
  readonly position: number;
  constructor(message: string, position: number);
}

export declare function renderToString(source: string, options?: RenderOptions): string;
export declare function render(source: string, element: HTMLElement, options?: RenderOptions): void;
