class Equal
  def eq(a, b) = a == b

  def ne(a, b) = a != b

  def arg(a, b) = a == b

  def arg_ne(a, b) = a != b

  def left(a, b) = a == b

  def left_ne(a, b) = a != b

  def paren(a, b)
    p((a) == b, (a) != b, (nil; a) == b, (a) == (b))
  end

  def slices(a)
    p a[0, 2] == a[1, 2], a[0, 2] != a[1, 2]
    p a[5, 1] == a[5, 1], a[5, 1] != a[5, 1]
    p [1] == a[5, 1], [1] != a[0, 1]
  end

  def ends(a)
    p a.first == a.last, a.first != a.last
    p [1] == a.first, a[0] == a[1]
  end
end

e = Equal.new
def_a = [1]
def_b = [2]
p e.eq(def_a, def_a), e.ne(def_a, def_a), e.arg(def_a, def_a)
p e.eq(def_a, def_b), e.ne(def_a, def_b), e.arg(def_a, def_b)
p e.eq(def_a, nil), e.ne(def_a, nil), e.arg(def_a, nil)
p e.eq(nil, def_a), e.ne(nil, def_a)
p e.eq(nil, nil), e.ne(nil, nil)
same = [1]
p e.eq(def_a, same), e.ne(def_a, same), e.arg_ne(def_a, same)
p e.arg_ne(def_a, def_a), e.arg_ne(def_a, def_b), e.arg_ne(def_a, nil)
p e.left(def_a, def_a), e.left(def_a, same), e.left(def_a, def_b), e.left(nil, def_a)
p e.left_ne(def_a, def_a), e.left_ne(def_a, same), e.left_ne(def_a, def_b)
p e.left_ne(nil, def_a)
e.paren(def_a, def_a)
e.paren(def_a, nil)
e.paren(nil, def_a)
e.paren(nil, nil)
e.slices([])
e.slices([1, 2, 3])
e.ends([])
e.ends([[1], [2]])
