a = [1, 2, 3, 4, 5]
p a.include?(3)
p a.include?(9)
b = [0] * 3
p b
p b.fill(7)
p [1, 2] + b
p a.reverse
p a.dup.rotate!(2)
p a.join(",")
p a.join
p a[1, 2]
p a[9, 2]
c = a.dup
p c.slice!(1, 2)
p c
c[0, 2] = [8, 9]
p c
c[0, 1] = [6, 6, 6]
p c
d = [1, 2]
d.concat([3])
p d
d.replace([4, 5])
p d
p d.clear
p "ab".to_s
p 10[1]
p ["a", "b"].join("-")
x = 0b1010
p x[1]
p x[0]
p x[-1]
p x[100]
p (-5)[100]
p (2**70)[70]
p (2**70)[3]
