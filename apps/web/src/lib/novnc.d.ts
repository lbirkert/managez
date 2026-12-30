declare module '@novnc/novnc' {
	export default class RFB {
		constructor(target: HTMLElement, urlOrChannel: string | WebSocket, options?: Record<string, unknown>);
		background: string;
		clipViewport: boolean;
		compressionLevel: number;
		dragViewport: boolean;
		focusOnClick: boolean;
		qualityLevel: number;
		resizeSession: boolean;
		scaleViewport: boolean;
		viewOnly: boolean;
		disconnect(): void;
		focus(options?: { preventScroll?: boolean }): void;
		sendCredentials(credentials: { password?: string; username?: string; target?: string }): void;
		clipboardPasteFrom(text: string): void;
		addEventListener(type: string, listener: (event: Event) => void): void;
		removeEventListener(type: string, listener: (event: Event) => void): void;
	}
}
