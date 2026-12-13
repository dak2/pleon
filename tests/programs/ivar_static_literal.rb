class IslTagged
  def initialize
    @tag = "n"
    @name = "box"
  end

  def grow
    @name << "!"
    @name
  end
end

a = IslTagged.new
b = IslTagged.new
puts a.grow
puts b.grow

class IslReader
  attr_reader :shown

  def initialize
    @shown = "r"
  end
end

class IslParent
  def initialize
    @kind = "p"
  end
end

class IslChild < IslParent
  def kind
    @kind
  end
end

class IslUnread
  def initialize
    @note = "u"
  end
end

class IslUnreadChild < IslUnread
end

r = IslReader.new
r.shown << "!"
puts IslReader.new.shown
c = IslChild.new
c.kind << "!"
puts IslChild.new.kind
IslUnreadChild.new
