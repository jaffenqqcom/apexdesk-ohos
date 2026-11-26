// The pages profile needs an entry page; NativeAbility loads the ability
// package's own page (the one that carries the XComponent) by route name, so
// this one is never shown.
@Entry
@Component
struct Home {
  build() {
    Column()
  }
}
