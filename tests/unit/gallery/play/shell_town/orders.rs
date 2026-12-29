use super::*;

fn resume(g: &Town) -> Town {
    let mut buf = [0; SAVE_LEN];
    g.encode_into(&mut buf).unwrap();
    let mut out = game();
    out.restore(Checkpoint::decode(&buf).unwrap());
    out
}

#[test]
fn a_seal_requires_landfall_and_cannot_pay_twice_after_resume() {
    let mut g = start();
    assert!(g.order.job.is_none());
    g.home.record = 3;
    g.show(Page::Haven);
    g.act(Command::Confirm);
    g.act(Command::Confirm);
    let first = g.order;
    assert!(first.job.is_some());
    g.act(Command::Order);
    assert_ne!(first, g.order);
    g.direction(1, true);
    let j = g.order.job.unwrap();
    g.act(Command::Order);
    assert_eq!(g.order.job, Some(j));
    assert_eq!(resume(&g).order, g.order);
    g.fulfil(j, 255);
    assert!(g.order.complete());
    assert!(!resume(&g).order.complete());
    assert_eq!(g.ledger.stamps, 0);
    g.sea.high = true;
    g.sea.elapsed = PERIOD - 1;
    g.sea.loot.fill(None);
    advance(&mut g, 1);
    assert_eq!(g.page, Page::Landfall);
    assert_eq!(g.trip.catch, 4 + FREIGHT);
    assert_eq!(g.ledger.sealed(g.trip.route), j.bit());
    let mut reopened = resume(&g);
    assert_eq!(reopened.order, g.order);
    assert_eq!(reopened.trip.catch, g.trip.catch);
    reopened.act(Command::Confirm);
    assert_ne!(reopened.order.job, Some(j));
    assert_eq!(reopened.order.progress, 0);
    assert_eq!(reopened.trip.catch, g.trip.catch);
    reopened.act(Command::Back);
    reopened.act(Command::Other);
    reopened.act(Command::Confirm);
    assert_eq!(reopened.page, Page::Wreck);
    assert!(reopened.order.job.is_none());
    assert_eq!(resume(&reopened).ledger.stamps, g.ledger.stamps);
}

#[test]
fn four_distinct_jobs_unlock_each_direct_route_without_cross_talk() {
    let mut g = start();
    g.home.record = 1;
    for route in Route::ALL {
        g.trip.route = route;
        assert_eq!(g.ledger.sealed(route), 0);
        for job in Job::ALL {
            g.order = Order {
                job: Some(job),
                progress: 0,
            };
            assert_eq!(g.ledger.missing(route), Some(job));
            for j in Job::ALL {
                if j != job {
                    g.fulfil(j, 10);
                }
            }
            assert_eq!(g.order.progress, 0);
            g.fulfil(job, job.quota());
            g.land_order();
        }
        assert!(g.ledger.surveyed(route));
    }
    assert_eq!(g.ledger.stamps, u32::MAX);
    g.trip = Trip::sail(&g.home, Route::Shoal);
    g.order = Order::default();
    g.show(Page::Haven);
    g.mark();
    let mut g = resume(&g);
    g.act(Command::Confirm);
    g.act(Command::Atlas);
    g.act(Command::Select(7));
    g.act(Command::Confirm);
    assert_eq!(g.page, Page::Sea);
    assert_eq!(g.trip.route, Route::Mangrove);
    assert!(g.order.job.is_some());
    assert_eq!(resume(&g).ledger.stamps, u32::MAX);
}

#[test]
fn uncharted_destinations_are_not_back_doors_to_locked_coasts() {
    let mut g = game();
    g.show(Page::Haven);
    g.act(Command::Confirm);
    g.act(Command::Atlas);
    g.act(Command::Select(6));
    g.act(Command::Confirm);
    assert_eq!(g.page, Page::Atlas);
    g.act(Command::Select(2));
    g.act(Command::Back);
    assert_eq!((g.page, g.selection), (Page::Chart, 2));
    g.act(Command::Atlas);
    g.act(Command::Confirm);
    assert_eq!(g.trip.route, Route::Cove);
    assert_eq!(g.page, Page::Sea);
}
