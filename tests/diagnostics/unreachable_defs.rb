class Ud
  def used(x)
    x + 1
  end

  def named(x)
    x.nope
  end

  def never(x)
    x.nope
  end

  def self.never_either
    1 + "s"
  end
end

puts Ud.new.used(1)

p :named
