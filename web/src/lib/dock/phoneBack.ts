// Android Chrome sends a close request to the topmost open UI. A browser
// Back button can instead request traversal to the previous hash route.
// Neither needs a synthetic history entry for a short-lived dock menu.
type PhoneWindow = Window & {
  CloseWatcher?: new () => EventTarget & { destroy(): void };
  navigation?: EventTarget & { currentEntry: { index: number } | null };
};

export function onPhoneMenuBack(close: () => void): () => void {
  const { CloseWatcher, navigation } = window as PhoneWindow;
  const watcher = CloseWatcher ? new CloseWatcher() : null;
  watcher?.addEventListener("close", close);
  function onNavigate(event: Event) {
    if (!event.cancelable || event.defaultPrevented) return;
    const { navigationType, destination } = event as Event & {
      navigationType: string;
      destination: { index: number; sameDocument: boolean };
    };
    const from = navigation?.currentEntry;
    if (navigationType !== "traverse" || !destination.sameDocument ||
        !from || from.index < 1 || destination.index !== from.index - 1) return;
    event.preventDefault();
    close();
  }
  navigation?.addEventListener("navigate", onNavigate);
  return () => {
    watcher?.destroy();
    navigation?.removeEventListener("navigate", onNavigate);
  };
}
