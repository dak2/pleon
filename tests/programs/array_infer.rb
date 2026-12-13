def infer_total(ys)
  s = 0
  ys.each { |y| s = s + y }
  s
end

xs = []
i = 0
while i < 3
  xs.push(i * 2)
  i = i + 1
end
puts xs
names = Array.new
names << "a"
names.push("b")
puts names.size
zs = []
puts infer_total(zs)
zs[0] = 4
puts infer_total(zs)
inner = []
inner.push(1)
outer = []
outer.push(inner)
puts outer.size
later = []
later = [1, 2]
puts later.size
fetched = []
fetched.push(1)
v = fetched.fetch(0)
v = 2
puts v + 1
ws = Array.new
ws.each { 0 }
puts ws.size
vs = []
puts vs.empty?
xa = []
xb = []
xb.push(xa.size)
puts xa.size
ya = []
yb = []
yb = ya
puts yb.size
def unused_empty
  zs = []
  zs.size
end
puts unused_empty
