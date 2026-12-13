def visit(ys)
  ys.each { |y| yield y }
end
def bad(ys) = visit(ys) { |y| next 1 if y == 0; "oops" }
def bare(ys) = visit(ys) { |y| next if y == 0; "oops" }
def valued(ys) = visit(ys) { |y| next "s" if y == 0; 1 }
x = [1].each { |v| break 1 if v == 0; break ["s"] }

# Names the defs above, so their errors stay errors.
[:bad, :bare, :valued].size
