use super::*;

#[test]
fn composition_preserves_both_identity_laws_exactly() {
    for transform in [
        Transform3D::IDENTITY,
        Transform3D::translate(Fixed::HALF, -Fixed::HALF),
        Transform3D::rotate_deg(Fixed::from_int(37)),
        Transform3D {
            m00: Fixed64::from_ratio(i64::MIN, 65536),
            m01: Fixed64::from_ratio(i64::MAX, 65536),
            m02: Fixed64::from_ratio(-7, 65536),
            m10: Fixed64::from_ratio(3, 65536),
            m11: Fixed64::from_ratio(-1, 65536),
            m12: Fixed64::from_ratio(13, 65536),
            m20: Fixed64::from_ratio(1, 65536),
            m21: Fixed64::from_ratio(-5, 65536),
            m22: Fixed64::ZERO,
        },
    ] {
        assert_eq!(Transform3D::IDENTITY.compose(&transform), transform);
        assert_eq!(transform.compose(&Transform3D::IDENTITY), transform);
    }
}

#[test]
fn composition_preserves_ordered_fixed_point_matrix_products() {
    let entries = |value: Transform3D| {
        [
            value.m00, value.m01, value.m02, value.m10, value.m11, value.m12, value.m20, value.m21,
            value.m22,
        ]
    };
    let transforms = [
        Transform3D::IDENTITY,
        Transform3D::translate(Fixed::HALF, -Fixed::HALF),
        Transform3D::scale(Fixed::from_ratio(7, 4), Fixed::from_ratio(-3, 2)),
        Transform3D::rotate_deg(Fixed::from_int(37)),
        Transform3D {
            m00: Fixed64::from_ratio(13, 7),
            m01: Fixed64::from_ratio(-5, 11),
            m02: Fixed64::from_ratio(17, 3),
            m10: Fixed64::from_ratio(3, 13),
            m11: Fixed64::from_ratio(-11, 7),
            m12: Fixed64::from_ratio(-13, 3),
            m20: Fixed64::from_ratio(1, 257),
            m21: Fixed64::from_ratio(-1, 131),
            m22: Fixed64::from_ratio(31, 29),
        },
    ];
    for left in transforms {
        for right in transforms {
            let result = entries(left.compose(&right));
            let lhs = entries(left);
            let rhs = entries(right);
            for row in 0..3 {
                for column in 0..3 {
                    let expected = lhs[row * 3] * rhs[column]
                        + lhs[row * 3 + 1] * rhs[3 + column]
                        + lhs[row * 3 + 2] * rhs[6 + column];
                    assert_eq!(result[row * 3 + column], expected);
                }
            }
        }
    }
}

#[test]
fn identity_passes_point() {
    let p = Point {
        x: Fixed::from_int(10),
        y: Fixed::from_int(20),
    };
    let out = Transform3D::IDENTITY.apply_point(p).unwrap();
    assert_eq!(out.x.to_int(), 10);
    assert_eq!(out.y.to_int(), 20);
}

#[test]
fn translate_applied() {
    let t = Transform3D::translate(Fixed::from_int(5), Fixed::from_int(-3));
    let p = t
        .apply_point(Point {
            x: Fixed::from_int(1),
            y: Fixed::from_int(1),
        })
        .unwrap();
    assert_eq!(p.x.to_int(), 6);
    assert_eq!(p.y.to_int(), -2);
}

#[test]
fn scale_applied() {
    let t = Transform3D::scale(Fixed::from_int(2), Fixed::from_int(3));
    let p = t
        .apply_point(Point {
            x: Fixed::from_int(4),
            y: Fixed::from_int(5),
        })
        .unwrap();
    assert_eq!(p.x.to_int(), 8);
    assert_eq!(p.y.to_int(), 15);
}

#[test]
fn rotate_90_degrees() {
    let t = Transform3D::rotate_deg(Fixed::from_int(90));
    let p = t
        .apply_point(Point {
            x: Fixed::ONE,
            y: Fixed::ZERO,
        })
        .unwrap();
    assert!(
        p.x.abs() < Fixed::from_ratio(1, 64),
        "x ≈ 0, got {}",
        p.x.to_f32()
    );
    assert!(
        (p.y - Fixed::ONE).abs() < Fixed::from_ratio(1, 64),
        "y ≈ 1, got {}",
        p.y.to_f32()
    );
}

#[test]
fn compose_is_associative() {
    let a = Transform3D::rotate_deg(Fixed::from_int(20));
    let b = Transform3D::translate(Fixed::from_int(5), Fixed::from_int(-3));
    let c = Transform3D::scale(Fixed::from_int(2), Fixed::ONE);
    let left = a.compose(&b).compose(&c);
    let right = a.compose(&b.compose(&c));
    let p = Point {
        x: Fixed::from_int(10),
        y: Fixed::from_int(10),
    };
    let pl = left.apply_point(p).unwrap();
    let pr = right.apply_point(p).unwrap();
    assert!((pl.x - pr.x).abs() < Fixed::from_ratio(5, 64));
    assert!((pl.y - pr.y).abs() < Fixed::from_ratio(5, 64));
}

#[test]
fn inverse_round_trip() {
    let t = Transform3D::rotate_deg(Fixed::from_int(30)).compose(&Transform3D::translate(
        Fixed::from_int(7),
        Fixed::from_int(-4),
    ));
    let inv = t.inverse().expect("affine is invertible");
    let p = Point {
        x: Fixed::from_int(12),
        y: Fixed::from_int(9),
    };
    let back = inv.apply_point(t.apply_point(p).unwrap()).unwrap();
    assert!((back.x - p.x).abs() < Fixed::from_ratio(5, 64));
    assert!((back.y - p.y).abs() < Fixed::from_ratio(5, 64));
}

#[test]
fn rotate_y_perspective_compresses_far_side() {
    // Plain parallel rotateY just scales x by cos. The combined
    // rotate_y_perspective additionally divides by (1 + x*sin/d),
    // so the "far" edge compresses further.
    let plain = Transform3D::rotate_y_deg(Fixed::from_int(45));
    let with_persp = Transform3D::rotate_y_perspective(Fixed::from_int(45), Fixed::from_int(400));
    let right_edge = Point {
        x: Fixed::from_int(50),
        y: Fixed::ZERO,
    };
    let p1 = plain.apply_point(right_edge).unwrap();
    let p2 = with_persp.apply_point(right_edge).unwrap();
    assert!(p2.x.to_f32().abs() < p1.x.to_f32().abs());
}

#[test]
fn perspective_xy_asymmetric() {
    let t = Transform3D::perspective_xy(Fixed::from_int(400), Fixed::from_int(200));
    // m20 != m21
    assert_ne!(t.m20, t.m21);
}

#[test]
fn apply_rect_returns_four_corners() {
    let t = Transform3D::IDENTITY;
    let r = Rect::new(10, 20, 30, 40);
    let q = t.apply_rect(r).unwrap();
    assert_eq!(q[0].x.to_int(), 10);
    assert_eq!(q[0].y.to_int(), 20);
    assert_eq!(q[2].x.to_int(), 40);
    assert_eq!(q[2].y.to_int(), 60);
}

#[test]
fn from_quad_maps_src_corners_to_dst() {
    let src = Rect::new(0, 0, 100, 80);
    let dst = [
        Point {
            x: Fixed::from_int(10),
            y: Fixed::from_int(20),
        },
        Point {
            x: Fixed::from_int(110),
            y: Fixed::from_int(15),
        },
        Point {
            x: Fixed::from_int(120),
            y: Fixed::from_int(100),
        },
        Point {
            x: Fixed::from_int(5),
            y: Fixed::from_int(95),
        },
    ];
    let h = Transform3D::from_quad(src, &dst).expect("non-degenerate");
    let corners = [
        Point {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        },
        Point {
            x: Fixed::from_int(100),
            y: Fixed::ZERO,
        },
        Point {
            x: Fixed::from_int(100),
            y: Fixed::from_int(80),
        },
        Point {
            x: Fixed::ZERO,
            y: Fixed::from_int(80),
        },
    ];
    // Q8.8 storage of Q16.16 matrix accumulates up to ~0.3 of
    // rounding across the solve; tolerance ≈ 1 pixel.
    for (i, c) in corners.iter().enumerate() {
        let out = h.apply_point(*c).expect("projects");
        assert!(
            (out.x - dst[i].x).abs() < Fixed::ONE,
            "corner {} x: got {} want {}",
            i,
            out.x.to_f32(),
            dst[i].x.to_f32()
        );
        assert!(
            (out.y - dst[i].y).abs() < Fixed::ONE,
            "corner {} y: got {} want {}",
            i,
            out.y.to_f32(),
            dst[i].y.to_f32()
        );
    }
}

#[test]
fn from_affine_matches_2d_application() {
    let t2d = super::super::Transform::rotate_deg(Fixed::from_int(30)).compose(
        &super::super::Transform::translate(Fixed::from_int(5), Fixed::ZERO),
    );
    let t3d = Transform3D::from_affine(t2d);
    let p = Point {
        x: Fixed::from_int(10),
        y: Fixed::from_int(10),
    };
    let p2 = t2d.apply_point(p);
    let p3 = t3d.apply_point(p).unwrap();
    assert!((p2.x - p3.x).abs() < Fixed::from_ratio(5, 64));
    assert!((p2.y - p3.y).abs() < Fixed::from_ratio(5, 64));
}

#[test]
fn point_in_quad_handles_large_widget() {
    let q = [
        Point {
            x: Fixed::from_int(0),
            y: Fixed::from_int(0),
        },
        Point {
            x: Fixed::from_int(800),
            y: Fixed::from_int(0),
        },
        Point {
            x: Fixed::from_int(800),
            y: Fixed::from_int(800),
        },
        Point {
            x: Fixed::from_int(0),
            y: Fixed::from_int(800),
        },
    ];
    assert!(point_in_quad(
        &q,
        Point {
            x: Fixed::from_int(400),
            y: Fixed::from_int(400),
        }
    ));
    assert!(!point_in_quad(
        &q,
        Point {
            x: Fixed::from_int(900),
            y: Fixed::from_int(400),
        }
    ));
}
