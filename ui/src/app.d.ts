declare global {
	namespace App {
		interface PageState {
			/** Something to hand to the next page, such as the selection a plan starts from. */
			draft?: unknown;
		}
	}
	interface Window {
		__TAURI_INTERNALS__?: unknown;
	}
}

export {};
