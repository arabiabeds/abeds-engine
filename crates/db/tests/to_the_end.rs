//! Work that goes on without who asked for it. How a server that stops waits for it is in `parity/listeners`.

use abeds_db::to_the_end;
use laravel::Application;
use tokio::sync::oneshot;

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .create()
}

#[laravel::test(app = app)]
async fn work_goes_on_when_nobody_waits() {
    let (go_on, may_go_on) = oneshot::channel::<()>();
    let (done, is_done) = oneshot::channel();
    let work = to_the_end(async move {
        may_go_on.await.unwrap();
        done.send("done").unwrap();
    });

    drop(work);
    go_on.send(()).unwrap();

    assert_eq!(is_done.await, Ok("done"));
}

#[laravel::test(app = app)]
async fn who_waits_hears_how_it_ended() {
    assert_eq!(to_the_end(async { 7 }).await.unwrap(), 7);
    let broken = to_the_end(async {
        assert_eq!(1, 2, "on purpose");
    });
    assert!(broken.await.unwrap_err().to_string().contains("panic"));
}
