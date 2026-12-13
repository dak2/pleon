class LutAttr
  TILE = [[1, 2], [3, 4]]

  def initialize
    @upd = {}
    @attr = []
  end

  def setup
    @upd = {}
    entries = {}
    @attr = (0..5).map do |i|
      bank = i & 1
      key = [i & 2, bank]
      entries[key] ||= [i, TILE[bank], bank]
      (((@upd[bank] ||= [])[i] ||= [nil, nil])[1] ||= []) << entries[key]
      entries[key]
    end
    p @attr
    p @upd
  end
end
LutAttr.new.setup
