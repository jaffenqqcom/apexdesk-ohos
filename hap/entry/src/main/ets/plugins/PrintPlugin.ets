import { print } from '@kit.BasicServicesKit';
import {
  AsyncPluginBase,
  BridgeCallContext,
  BridgeContextRequirement,
  BridgeTypedValue,
} from '@ohos-rs/ability';

const PRINT_ACTION = 'print';
const ACK_TYPE = 'ohos.print.PrintAck';

interface PrintRequest {
  uri: string;
}

/**
 * The system's print dialog (Print Kit). Rust writes the PDF into the app's
 * sandbox, hands over its `file://` URI, and the system shows its own print UI:
 * no CUPS client and no printer list are needed on the device.
 */
export class PrintPlugin extends AsyncPluginBase {
  readonly id = 'ohos.print';
  readonly requires: BridgeContextRequirement[] = ['ui-context'];

  async invokeAsync(
    action: string,
    payload: BridgeTypedValue,
    _context: BridgeCallContext,
  ): Promise<BridgeTypedValue> {
    if (action !== PRINT_ACTION) {
      throw new Error(`Unsupported ohos.print action '${action}'`);
    }
    const request = payload.value as PrintRequest;
    await print.print([request.uri]);
    return { typeName: ACK_TYPE, value: { accepted: true } };
  }
}
