// The only hand-written JS in Akapela. The web platform requires a JS module
// to register an AudioWorklet processor, so this registers one that forwards
// raw microphone samples to Rust and does nothing else. All processing is in
// Rust: see web/mod.rs. Keep it this small.
registerProcessor("akapela-capture", class extends AudioWorkletProcessor {
  process(inputs) {
    const channel = inputs[0] && inputs[0][0];
    if (channel) this.port.postMessage(channel.slice());
    return true;
  }
});
