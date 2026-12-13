a = [1, 2, 3, 4, 5]
a.fill(7)
p a
e = [1]
e.pop
e.fill(3)
p e
f = [1.5, 2.5, 3.5]
f.fill(0.25)
p f
s = ["a", "b"]
s.fill("z")
p s

p [1, 2, 3, 4, 5].rotate!(2)
p [1, 2, 3, 4, 5].rotate!(-1)
p [1, 2, 3, 4, 5].rotate!(-100)
p [1, 2, 3, 4, 5].rotate!(1000003)
p [1, 2, 3, 4, 5].rotate!(5)
p [1.5, 2.5, 3.5].rotate!(1)
z = [] #: Array[Integer]
p z.rotate!(3)

b = [1, 2, 3, 4, 5, 6]
p b.slice!(1, 2)
p b
p b.slice!(-2, 5)
p b
p b.slice!(5, 1)
p b.slice!(2, 0)
p b.slice!(1, -1)
p b.slice!(0, 100)
p b

c = [1, 2, 3]
c.concat(c)
p c
c.concat([])
c.concat([9] * 100)
p c.size
d = [1, 2, 3]
d.replace(d)
p d
d.replace([7, 8])
p d
d.replace([])
p d
p [1, 2] + [3, 4, 5]
p z + z
g = [1, 2]
p g + g
p ["x"] + ["y"]
p [1.5] + [2.5]

p [0] * 0
p z * 5
p [1, 2] * 3
p ["a"] * 2
p [1.5, 2.5] * 2
h = [1, nil]
p h * 2
begin
  [0] * -1
rescue ArgumentError => ex
  puts ex.message
end
begin
  [0, 1] * (2**62)
rescue ArgumentError => ex
  puts ex.message
end
begin
  [0] * (2**70)
rescue RangeError => ex
  puts ex.class
end

i = [1, 2, 3, 4]
i[1, 2] = [9]
p i
i[1, 0] = [5, 6, 7]
p i
i[0, 2] = [0, 0]
p i
i[2, 10] = []
p i
i[6, 1] = [4, 5]
p i
i[1, 3] = i
p i

p 5[-100]
p 5[-(2**70)]
p 5[2**70]
p((-5)[2**70])
p((2**80)[-(2**70)])
p((2**80)[80])
p((-(2**80))[2**70])
p 5[100]
p((-5)[100])
p 5[0]
p 5[2]
p((-5)[63])
p((-5)[64])
