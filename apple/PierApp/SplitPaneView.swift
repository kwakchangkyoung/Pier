import AppKit
import SwiftUI

private enum SplitPaneLayout {
    static let minimumPaneWidth: CGFloat = 280
    static let dividerWidth: CGFloat = 8
}

/// 로컬/원격 패널을 비율로 나누고 드래그 가능한 구분선을 제공한다.
/// HSplitView는 초기 비율을 지정할 수 없어 여기서 직접 폭을 계산한다.
struct SplitPaneView<Left: View, Right: View>: View {
    /// 로컬 패널이 분할 영역에서 차지하는 비율. 창 크기가 바뀌어도 유지된다.
    @AppStorage("splitPane.localFraction") private var localFraction = 0.5
    /// 드래그 시작 시점의 비율. 매 변경마다 누적하지 않고 이 값에 이동량을 더한다.
    @State private var dragStartFraction: Double?
    @State private var isDividerHovered = false

    private let left: Left
    private let right: Right

    init(@ViewBuilder left: () -> Left, @ViewBuilder right: () -> Right) {
        self.left = left()
        self.right = right()
    }

    var body: some View {
        GeometryReader { geometry in
            let totalWidth = geometry.size.width
            let fraction = clampedFraction(localFraction, width: totalWidth)
            let leftWidth = totalWidth * CGFloat(fraction)
            let rightWidth = max(totalWidth - leftWidth, 0)

            ZStack(alignment: .topLeading) {
                HStack(spacing: 0) {
                    left
                        .frame(width: leftWidth, height: geometry.size.height)
                    right
                        .frame(width: rightWidth, height: geometry.size.height)
                }
                divider(height: geometry.size.height, totalWidth: totalWidth)
                    .offset(x: max(leftWidth - SplitPaneLayout.dividerWidth / 2, 0))
            }
        }
    }

    /// 실제 선은 1pt로 보이게 하고, 잡기 쉽게 주변까지 히트 영역을 넓힌다.
    private func divider(height: CGFloat, totalWidth: CGFloat) -> some View {
        ZStack {
            Color.clear
            Rectangle()
                .fill(Color(nsColor: .separatorColor))
                .frame(width: 1)
        }
        .frame(width: SplitPaneLayout.dividerWidth, height: height)
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 1, coordinateSpace: .global)
                .onChanged { value in
                    guard totalWidth > 0 else { return }
                    if dragStartFraction == nil {
                        dragStartFraction = clampedFraction(localFraction, width: totalWidth)
                    }
                    let startFraction = dragStartFraction ?? localFraction
                    let delta = Double(value.translation.width / totalWidth)
                    localFraction = clampedFraction(startFraction + delta, width: totalWidth)
                }
                .onEnded { _ in
                    dragStartFraction = nil
                }
        )
        .simultaneousGesture(
            TapGesture(count: 2).onEnded {
                localFraction = 0.5
            }
        )
        .onHover { hovering in
            guard hovering != isDividerHovered else { return }
            isDividerHovered = hovering
            if hovering {
                NSCursor.resizeLeftRight.push()
            } else {
                NSCursor.pop()
            }
        }
        .onDisappear {
            if isDividerHovered {
                NSCursor.pop()
                isDividerHovered = false
            }
        }
    }

    /// 두 패널의 최소 폭을 지킬 수 있으면 비율을 그 범위로 제한한다.
    /// 창이 너무 좁으면 어차피 최소 폭을 동시에 만족할 수 없으므로 비율대로 나눈다.
    private func clampedFraction(_ candidate: Double, width: CGFloat) -> Double {
        let bounded = min(max(candidate, 0), 1)
        guard width >= SplitPaneLayout.minimumPaneWidth * 2 else { return bounded }
        let minimumFraction = Double(SplitPaneLayout.minimumPaneWidth / width)
        return min(max(bounded, minimumFraction), 1 - minimumFraction)
    }
}
