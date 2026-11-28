import 'libapexdesk.so';
import { AbilityConstant, Want } from '@kit.AbilityKit';
import { AsyncBridgePlugin, LazyPlugin, NativeAbility } from '@ohos-rs/ability';
import { CursorPlugin } from '@ohos-rs/ability-plugin-cursor';
import { FilePickerPlugin } from '@ohos-rs/ability-plugin-filepicker';
import { FileDropInPlugin } from '@ohos-rs/ability-plugin-filedropin';
import { FileLaunchPlugin } from '@ohos-rs/ability-plugin-filelaunch';
import { ImePlugin } from '@ohos-rs/ability-plugin-ime';
import { OpenBySysPlugin } from '@ohos-rs/ability-plugin-openbysys';
import { PrintPlugin } from '@ohos-rs/ability-plugin-print';
import { UrlPlugin } from '@ohos-rs/ability-plugin-url';
import { SpeakPlugin } from '@ohos-rs/ability-plugin-tts';

// One shared instance: onCreate/onNewWant hand it the want, which may arrive
// before the plugin itself is installed (it buffers until onInstall).
const fileLaunch = new FileLaunchPlugin();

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
    new LazyPlugin((): AsyncBridgePlugin => new CursorPlugin()),
    new LazyPlugin((): AsyncBridgePlugin => new FilePickerPlugin()),
    new LazyPlugin((): AsyncBridgePlugin => new FileDropInPlugin()),
    new LazyPlugin((): AsyncBridgePlugin => fileLaunch),
    new LazyPlugin((): AsyncBridgePlugin => new UrlPlugin()),
    new LazyPlugin((): AsyncBridgePlugin => new OpenBySysPlugin()),
    new LazyPlugin((): AsyncBridgePlugin => new PrintPlugin()),
    new LazyPlugin((): AsyncBridgePlugin => new SpeakPlugin()),
  ];

  onCreate(want: Want, launchParam: AbilityConstant.LaunchParam): void {
    super.onCreate(want, launchParam);
    fileLaunch.openFromWant(want);
  }

  onNewWant(want: Want, launchParam: AbilityConstant.LaunchParam): void {
    super.onNewWant(want, launchParam);
    fileLaunch.openFromWant(want);
  }
}
