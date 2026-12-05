use shadow_rs::ShadowBuilder;

fn main() {
    ShadowBuilder::builder().build().expect("failed to build shadow.rs");
}
