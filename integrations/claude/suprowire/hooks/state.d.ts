declare module 'claude-code' {
  interface PluginState {
    suprowire: { receipt: StateFamily<'Delivered' | 'Read'> }
  }
}
