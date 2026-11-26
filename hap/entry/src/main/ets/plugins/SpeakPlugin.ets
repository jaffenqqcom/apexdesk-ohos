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

let engine: textToSpeech.TextToSpeechEngine | undefined = undefined;
let engineLanguage = '';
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
      finishUtterance(true, 'complete');
    },
    onStop: (requestId: string, response: Object): void => {
      finishUtterance(true, 'stop');
    },
    onError: (requestId: string, errorCode: number, errorMessage: string): void => {
      console.error(`ohos.speak: error ${requestId} code=${errorCode} message=${errorMessage}`);
      finishUtterance(false, `${errorCode}: ${errorMessage}`);
    },
  });
}

function engineLanguageFor(lang: string): string {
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
  const extra: Record<string, Object> = {
    'style': 'interaction-broadcast',
    'locate': 'CN',
    'name': 'apexdesk',
    'isBackStage': true,
  };
  const params: textToSpeech.CreateEngineParams = {
    language: wanted,
    person: 13,
    online: 1,
    extraParams: extra,
  };
  try {
    engine = await textToSpeech.createEngine(params);
  } catch (error) {
    throw new Error(`createEngine failed: ${JSON.stringify(error)}`);
  }
  if (engine === undefined) {
    throw new Error('createEngine returned no engine');
  }
  engineLanguage = wanted;
  listen(engine);
  return engine;
}

/** Read Aloud through the system's speech engine (Core Speech Kit). */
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
    const speech = await ensureEngine(request.lang);
    const extra: Record<string, Object> = {
      'style': 'interaction-broadcast',
      'locate': 'CN',
    };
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
