import 'libapexdesk.so';
import { AsyncBridgePlugin, LazyPlugin, NativeAbility } from '@ohos-rs/ability';
import { FilePickerPlugin } from '@ohos-rs/ability-plugin-filepicker';
import { ImePlugin } from '@ohos-rs/ability-plugin-ime';

// EntryAbility: the HAP's entry point. NativeAbility hands the window, the
// XComponent surface, input/IME events and the lifecycle down to the native
// module (libapexdesk.so), whose #[ability] entry starts ApexDesk.
// moduleName names that library; loadMode "sync" loads it before the first
// page draws, so the surface never appears without a renderer.
export default class EntryAbility extends NativeAbility {
  public moduleName: string = 'apexdesk';
  public defaultPage: boolean = true;
  public loadMode: 'sync' | 'async' = 'sync';
  public bridgePlugins: LazyPlugin[] = [
    new LazyPlugin((): AsyncBridgePlugin => new ImePlugin()),
    new LazyPlugin((): AsyncBridgePlugin => new FilePickerPlugin()),
  ];
}