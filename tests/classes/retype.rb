x = 1
puts x
x = true
puts "x=#{x}"
p !x
a = 1
a = nil
p a
a = "s"
puts "a=#{a}|#{a.to_s}"
flags = [true]
puts "f#{flags[0]}#{flags[3]}"
y = [1, 2.0][5]
puts "y=#{y.to_s}"
n = 1
n, m = "s", 2
p n, m

class RtA
end

class RtB < RtA
end

j = RtB
j = RtA
p j

def rt_widen(v)
  v = "str" if v > 5
  p v
end
rt_widen(3)
rt_widen(9)

def rt_conf(opt)
  opt = { romfile: opt } if opt.is_a?(String)
  opt = { list: opt.size } if opt.is_a?(Array)
  p({ a: 1 }.merge(opt))
end
rt_conf(["a", "b"])

def rt_maybe(i)
  [nil, true][i]
end

def rt_to_i(v)
  p v.to_i
end

def rt_pick(i)
  case i
  when 0 then 1
  when 1 then true
  when 2 then "42x"
  when 3 then nil
  else :sym
  end
end

5.times do |i|
  v = rt_pick(i)
  p !!v
  puts "#{v}|#{v.to_s}|"
  begin
    p v.to_i
  rescue NoMethodError => e
    puts e.message
  end
end

[0, 14].each do |color|
  level0, level1 = [[3, 4], [5, 6]][color % 2]
  level0 = level1 = nil if color >= 0x0e
  p [level0, level1]
end

flag = [true][0]
puts flag.to_s
puts "<#{flag}>"
p !flag
missing = [false][3]
p missing.to_s, !missing
p rt_maybe(1).to_s, rt_maybe(0).to_s
p [true, false].map(&:to_s)

def rt_flag(flag = false)
  flag = 3 if flag
  p flag
end
rt_flag
rt_flag(false)
rt_flag(true)

def rt_key(k: true)
  k = "on" if k
  p k
end
rt_key
rt_key(k: false)
rt_key(k: true)

def rt_name(name = "abc")
  name = name.size if name.size > 2
  p name
end
rt_name
rt_name("de")
rt_name("fghi")

def rt_label(label: "x")
  label = nil if label == "x"
  p label
end
rt_label
rt_label(label: "y")

def rt_opt(name = nil)
  name = 0 unless name
  p name
end
rt_opt
rt_opt(nil)
rt_opt("z")

def rt_chain(a = "q", b = a.size)
  a = b if b > 1
  p [a, b]
end
rt_chain
rt_chain("qq")
rt_chain("qq", 1)

def rt_yielding(flag = false)
  flag = "yes" if flag
  yield
  p flag
end
rt_yielding { p 1 }
rt_yielding(true) { p 2 }

begin
  rt_to_i([1, 2])
rescue NoMethodError => e
  puts e.message
end

[1, 9].each do |v|
  v = "big" if v > 5
  p v
end
p([2, 7].map { |v| v = nil if v > 5; v })
{ 1 => 2, 8 => 9 }.each do |low, high|
  low = "l#{low}" if high > 5
  p low
end

def rt_twice
  yield 4
  yield 40
end
rt_twice do |v|
  v = "big" if v > 5
  p v
end

shrink = ->(v) { v = "big" if v > 5; p v } #: ^(Integer) -> void
shrink.call(1)
shrink.call(9)

kept = ->(v) { f = -> { p v }; v = "s#{v}"; f.call } #: ^(Integer) -> void
kept.call(3)

err = 1
p err + 1
begin
  raise "boom"
rescue => err
  puts err.message
end
p err.is_a?(StandardError)

def rt_rescued(n)
  2.times do
    p n + 1 if n.is_a?(Integer)
    begin
      raise ArgumentError, "bad #{n.is_a?(Integer)}"
    rescue ArgumentError => n
      puts n.message
    end
  end
end
rt_rescued(5)

class RtBase
  def show(v)
    p v + 1
  end
end

class RtSub < RtBase
  def show(v)
    super
    v = "str" if v > 5
    p v
  end
end
RtSub.new.show(2)
RtSub.new.show(9)

class RtGuard < RtBase
  def show(v)
    v = "str" if v > 5
    if v.is_a?(Integer)
      super
    else
      puts v
    end
  end
end
RtGuard.new.show(2)
RtGuard.new.show(9)

def rt_generic(x)
  y = nil
  y = x
  z = 1
  z = x
  p y, z
  x
end
rt_generic(1)
rt_generic("a")

def rt_text(v)
  s = v.to_s
  t = "#{v}"
  p s, t, t.frozen?
  t << "?"
  p t, "#{v}", "<#{v}>", "#{v}#{v}"
end
rt_text(nil)
rt_text(12)
rt_text(1 << 80)
rt_text(true)
rt_text(false)
rt_text(+"")
rt_text(+"abc")
rt_text(+"é")
rt_text("é".b)
rt_text("abc".b)
rt_text(:sym)
rt_text(:"é x")
rt_text(["x", "y"])
rt_text(["é", "a".b])

def rt_mixed(a, b)
  s = "#{a}#{b}"
  p s, "x#{a}-#{b}y"
end

def rt_wide(a, b)
  s = "#{a}#{b}"
  s << "é"
  p s, "é#{a}", "#{b}é"
end
rt_mixed("é".b, 1)
rt_mixed(1, "é".b)
rt_mixed("abc".b, "é")
rt_mixed("é", "abc".b)
rt_mixed(nil, "é".b)
rt_mixed("é".b, nil)
rt_mixed(["é"], true)
rt_mixed(:"é", nil)
rt_mixed(nil, nil)
rt_wide("abc".b, nil)
rt_wide(1, "abc".b)
rt_wide("é", "abc".b)
rt_wide(["é"], true)
rt_wide(nil, "é")

def rt_bool(b)
  s = b.to_s
  t = "#{b}"
  t << "?"
  p s, t, b.to_s, "#{b}", "#{b}".frozen?, "<#{b}#{!b}>"
end
2.times do
  rt_bool(true)
  rt_bool(false)
end

def rt_bool_guard(b)
  return if b.nil?
  p b.to_s, "#{b}", "a#{b}"
end
rt_bool_guard(true)
rt_bool_guard(false)
rt_bool_guard(nil)

def rt_late(v)
  p "#{v}-#{v.is_a?(Array) ? (v << "9").size : 0}"
  p "#{v}-#{v.is_a?(String) ? (v << "z").size : 0}"
end
rt_late(["1"])
rt_late(+"s")
rt_late(4)

def rt_number(v)
  n = v.to_i
  p n, n + 1
end
rt_number(nil)
rt_number(7)
rt_number(-7)
rt_number(4611686018427387903)
rt_number(4611686018427387904)
rt_number(-(1 << 70))
rt_number("123456789012345678901234567890")
rt_number("x")

def rt_real(v)
  n = v.to_i
  p n, "#{v}", "<#{v}>", v.to_s
end
rt_real(3)
rt_real(2.5)
rt_real(-2.9)
rt_real(1.5e30)
rt_real(1 << 70)

rt_list = []
rt_list = "s"
p rt_list
rt_made = Array.new
rt_made << 1
p rt_made
rt_made = :made
p rt_made
rt_table = {}
rt_table = "t"
p rt_table
rt_back = []
rt_back = 1
rt_back = []
p rt_back
rt_filled = []
rt_filled << "a"
p rt_filled
rt_filled = nil
p rt_filled

rt_said = 1
rt_said = "two"
puts "#{rt_said}"
rt_said = "three" #: String
puts "#{rt_said}"
rt_said = 3 #: Integer
p rt_said

rt_ahead = 1
rt_ahead = "t" #: String
p rt_ahead
rt_ahead = "s"
p rt_ahead

rt_opt = 1
p rt_opt
rt_opt = nil #: Integer?
p rt_opt

rt_i = 0
while rt_i < 3
  rt_late = rt_i
  rt_late = "late#{rt_i}"
  rt_i += 1
end
p rt_late

rt_a = 1
rt_b = rt_a
rt_c = rt_b
rt_a = "s"
p rt_a, rt_b, rt_c

rt_gone = {}
rt_gone = nil
p rt_gone
rt_none = []
rt_none = nil
p rt_none
