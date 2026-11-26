import { textToSpeech } from '@kit.CoreSpeechKit';
import {
  AsyncPluginBase,
  BridgeCallContext,
  BridgeContextRequirement,
  BridgeTypedValue,
} from '@ohos-rs/ability';

const SPEAK_ACTION = 'speak';
const STOP_ACTION = 'stop';
const ACK_TYPE = 'ohos.speak.SpeakAck';

interface SpeakRequest {
  text: string;
  lang: string;
  rate: number;
}

/** One engine per language; switching rebuilds it. */
let engine: textToSpeech.TextToSpeechEngine | undefined = undefined;
let engineLanguage = '';
/** Resolves the utterance in flight when the engine reports its end. */
let settle: ((ok: boolean, detail: string) => void) | undefined = undefined;

function finishUtterance(ok: boolean, detail: string): void {
  const pending = settle;
  settle = undefined;
  if (pending !== undefined) {
    pending(ok, detail);
  }
}

function listen(target: textToSpeech.TextToSpeechEngine): void {
  target.setListener({
    onStart: (requestId: string, response: Object): void => {
      console.info(`ohos.speak: start ${requestId}`);
    },
    onComplete: (requestId: string, response: Object): void => {
      console.info(`ohos.speak: complete ${requestId}`);
      finishUtterance(true, 'complete');
    },
    onStop: (requestId: string, response: Object): void => {
      console.info(`ohos.speak: stop ${requestId}`);
      finishUtterance(true, 'stop');
    },
    onError: (requestId: string, errorCode: number, errorMessage: string): void => {
      console.error(`ohos.speak: error ${requestId} code=${errorCode} message=${errorMessage}`);
      finishUtterance(false, `${errorCode}: ${errorMessage}`);
    },
  });
}

function engineLanguageFor(lang: string): string {
  // The engine wants a full BCP-47 name ("zh-CN"); the interface passes the
  // language file's code ("zh", "zh-Hant", "en").
  const code = lang.replace('_', '-').toLowerCase();
  if (code.startsWith('zh')) {
    const traditional = code.includes('hant') || code.includes('tw') || code.includes('hk') || code.includes('mo');
    return traditional ? 'zh-TW' : 'zh-CN';
  }
  if (code.startsWith('en')) {
    return 'en-US';
  }
  if (code.length >= 5 && code.includes('-')) {
    return lang.replace('_', '-');
  }
  return 'zh-CN';
}

async function ensureEngine(lang: string): Promise<textToSpeech.TextToSpeechEngine> {
  const wanted = engineLanguageFor(lang);
  if (engine !== undefined && engineLanguage === wanted) {
    return engine;
  }
  if (engine !== undefined) {
    try {
      await engine.shutdown();
    } catch (error) {
      console.warn(`ohos.speak: shutting the old engine down failed: ${String(error)}`);
    }
    engine = undefined;
  }
  // online: 1 is the on-device engine (0, the cloud one, is not offered).
  const extra: Record<string, Object> = {
    'style': 'interaction-broadcast',
    'locate': 'CN',
    'name': 'apexdesk',
    // The SDK documents this flag for playback that survives losing the
    // foreground audio focus, which a desktop-shaped window can hit.
    'isBackStage': true,
  };
  const params: textToSpeech.CreateEngineParams = {
    language: wanted,
    // 13 is the recommended Mandarin voice (0 also works); see the SDK's
    // VoiceInfo notes. English voices have to be downloaded first.
    person: 13,
    online: 1,
    extraParams: extra,
  };
  try {
    const query: textToSpeech.VoiceQuery = {
      requestId: `apexvoices${Date.now()}`,
      online: 1,
      extraParams: { 'style': 'interaction-broadcast', 'locate': 'CN' },
    };
    const voices = await textToSpeech.listVoices(query);
    console.info(`ohos.speak: voices ${JSON.stringify(voices)}`);
  } catch (error) {
    console.warn(`ohos.speak: listVoices failed: ${JSON.stringify(error)}`);
  }
  console.info(`ohos.speak: creating engine for ${wanted}`);
  try {
    engine = await textToSpeech.createEngine(params);
  } catch (error) {
    const detail = JSON.stringify(error);
    console.error(`ohos.speak: createEngine failed: ${detail}`);
    throw new Error(`createEngine failed: ${detail}`);
  }
  if (engine === undefined) {
    console.error('ohos.speak: createEngine returned no engine');
    throw new Error('createEngine returned no engine');
  }
  engineLanguage = wanted;
  listen(engine);
  console.info('ohos.speak: engine ready');
  return engine;
}

/**
 * Read Aloud through the system's speech engine (Core Speech Kit).
 *
 * `speak` resolves when the engine reports the end of the utterance, so the
 * Rust side can move on to the next paragraph; `stop` interrupts it.
 */
export class SpeakPlugin extends AsyncPluginBase {
  readonly id = 'ohos.speak';
  readonly requires: BridgeContextRequirement[] = ['ui-context'];

  async invokeAsync(
    action: string,
    payload: BridgeTypedValue,
    _context: BridgeCallContext,
  ): Promise<BridgeTypedValue> {
    if (action === STOP_ACTION) {
      if (engine !== undefined) {
        try {
          // A stopped engine does not reliably speak again on this device, so
          // it is shut down and rebuilt for the next utterance.
          await engine.shutdown();
        } catch (error) {
          console.warn(`ohos.speak: shutdown failed: ${String(error)}`);
        }
        engine = undefined;
        engineLanguage = '';
      }
      finishUtterance(true, 'stopped');
      return { typeName: ACK_TYPE, value: { accepted: true } };
    }
    if (action !== SPEAK_ACTION) {
      throw new Error(`Unsupported ohos.speak action '${action}'`);
    }
    const request = payload.value as SpeakRequest;
    console.info(`ohos.speak: speaking ${request.text.length} chars, rate ${request.rate}, lang ${request.lang}`);
    const speech = await ensureEngine(request.lang);
    // SpeakParams.extraParams documents style, locate, name and isBackStage
    // only; speed/volume are not part of it.
    const extra: Record<string, Object> = {
      'style': 'interaction-broadcast',
      'locate': 'CN',
    };
    // The request ID may hold letters, digits and Chinese characters only:
    // a dash makes the call fail parameter validation.
    const params: textToSpeech.SpeakParams = {
      requestId: `apexdesk${Date.now()}`,
      extraParams: extra,
    };
    await new Promise<void>((resolve: () => void, reject: (reason: Error) => void): void => {
      let settled = false;
      const finish = (ok: boolean, detail: string): void => {
        if (settled) {
          return;
        }
        settled = true;
        if (ok) {
          resolve();
        } else {
          reject(new Error(detail));
        }
      };
      let synthesised = false;
      settle = (ok: boolean, detail: string): void => {
        if (!ok) {
          finish(false, detail);
          return;
        }
        if (detail === 'complete') {
          // "complete" covers synthesis *or* playback. The first one says the
          // audio is ready while it keeps playing; the second one (as the SDK
          // reports both) is the real end. The timer covers engines that send
          // only one.
          if (synthesised) {
            finish(true, 'played');
            return;
          }
          synthesised = true;
          const hold = Math.min(20000, Math.max(800, request.text.length * 220));
          setTimeout((): void => finish(true, 'played'), hold);
        } else {
          finish(true, detail);
        }
      };
      speech.speak(request.text, params);
    });
    return { typeName: ACK_TYPE, value: { accepted: true } };
  }
}
